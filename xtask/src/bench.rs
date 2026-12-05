//! Measures release servers on the same source documents, one process at a time.

use std::{
    env, fs,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use clap::{Args, ValueEnum};
use serde::Deserialize;
use serde_json::{Value, from_value, json};

mod cpu;
mod inputs;
mod memory;
mod stdio;

use inputs::{Input, Name, Range};
use memory::Reading;
use stdio::{Reply, Server, Timing};

const WARMUP_URI: &str = "file:///x1-bench/empty.rs";
const MIB: f64 = 1024.0 * 1024.0;
const DISK_EDITS: i32 = 50;
const DISK_PAUSE: Duration = Duration::from_millis(150);

/// Selects the executables, inputs, and repetitions for a comparison.
#[derive(Args)]
pub(super) struct Options {
    /// Release executable to measure. Repeat to compare executables.
    #[arg(long, value_name = "PATH")]
    server: Vec<PathBuf>,
    /// Input to generate. Repeat to select multiple inputs. Defaults to all.
    #[arg(long, value_enum)]
    input: Vec<Name>,
    /// Number of measurements per executable and input.
    #[arg(long, default_value = "4")]
    runs: NonZeroUsize,
    /// Also sample current memory this many seconds after the post-close response.
    #[arg(long, value_name = "SECONDS")]
    settle: Option<u64>,
    /// Measure repeated TypeScript edits with an empty disk cache (macOS and Linux).
    #[arg(long)]
    disk_cache: bool,
}

/// Durations measured during one complete server lifetime.
struct Times {
    startup: Duration,
    initialize: Duration,
    first: Duration,
    unchanged: Duration,
    closed: Duration,
}

impl Times {
    /// The durations in the order used by the timing table.
    fn milliseconds(&self) -> [f64; 5] {
        [
            self.startup,
            self.initialize,
            self.first,
            self.unchanged,
            self.closed,
        ]
        .map(|duration| duration.as_secs_f64() * 1_000.0)
    }
}

/// The timing and memory readings of a successful trial.
struct Trial {
    times: Times,
    edits: Vec<Duration>,
    cpu: Option<cpu::Usage>,
    peak: Option<u64>,
    settled: Option<u64>,
}

/// A CodeLens with the range and command used to verify the workload.
#[derive(Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
struct Lens {
    range: Range,
    command: Command,
}

/// The two CodeLens commands expected for each untranslated comment.
#[derive(Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(tag = "command", content = "arguments")]
enum Command {
    #[serde(rename = "translation-lsp.translate-lens")]
    Translate([Target; 1]),
    #[serde(rename = "translation-lsp.menu")]
    Settings([String; 1]),
}

/// The version echoed by the server when it recognizes a comment.
#[derive(Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
struct Target {
    version: i32,
}

/// Runs each input against the warmed candidates and prints the results.
pub(super) fn run(root: &Path, options: Options) -> Result<()> {
    if options.disk_cache {
        ensure!(
            cfg!(any(target_os = "macos", target_os = "linux")),
            "--disk-cache requires macOS or Linux"
        );
        ensure!(
            matches!(options.input.as_slice(), [] | [Name::TypeScript]),
            "--disk-cache uses the TypeScript input"
        );
    }
    let binaries = resolve_binaries(root, options.server)?;
    let names = if options.disk_cache {
        &[Name::TypeScript]
    } else if options.input.is_empty() {
        Name::value_variants()
    } else {
        &options.input
    };
    let repeats = options.runs.get();

    for (index, binary) in binaries.iter().enumerate() {
        let version =
            warm_up(binary).with_context(|| format!("Warming up {}", binary.display()))?;
        println!("Server {}: {} ({version})", index + 1, binary.display());
    }
    println!("Trials per server and input: {repeats}. Times in ms. Memory in MiB.");
    println!("Each value is the median [min–max].");
    if options.disk_cache {
        println!(
            "Empty disk cache: {DISK_EDITS} edits per trial, at least {} ms after each CodeLens response before the next edit or close.",
            DISK_PAUSE.as_millis()
        );
    }

    for &name in names {
        let input = inputs::generate(name);
        let mut trials: Vec<Vec<Trial>> = binaries.iter().map(|_| Vec::new()).collect();
        for round in 0..repeats {
            for index in candidate_order(binaries.len(), round) {
                let context = || {
                    format!(
                        "Server {} / {} / trial {}",
                        index + 1,
                        name.language(),
                        round + 1
                    )
                };
                let trial = measure(
                    &binaries[index],
                    &input,
                    options.settle,
                    options.disk_cache,
                    &context,
                )
                .with_context(context)?;
                trials[index].push(trial);
            }
        }
        print_results(&input, &trials, options.settle, options.disk_cache);
    }
    Ok(())
}

/// Resolves all executable paths before any server is started.
fn resolve_binaries(root: &Path, mut supplied: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    if supplied.is_empty() {
        let target = env::var_os("CARGO_TARGET_DIR")
            .map_or_else(|| root.join("target"), |path| root.join(path));
        let executable = if cfg!(windows) {
            "translation-lsp.exe"
        } else {
            "translation-lsp"
        };
        supplied.push(target.join("release").join(executable));
    }
    supplied.into_iter().map(|path| {
        let binary = fs::canonicalize(&path).with_context(|| format!(
            "Finding {}. Build with cargo build -p translation-lsp --release --locked or pass --server PATH",
            path.display()
        ))?;
        ensure!(binary.is_file(), "{} is not a file", binary.display());
        Ok(binary)
    }).collect()
}

/// Rotates the first candidate in each repetition.
fn candidate_order(count: usize, round: usize) -> impl Iterator<Item = usize> {
    let first = round % count;
    (first..count).chain(0..first)
}

/// Runs each executable once before collecting timing samples.
fn warm_up(binary: &Path) -> Result<String> {
    let mut server = Server::spawn(binary, false)?;
    let reply = initialize(&mut server, false)?;
    let version = reply.result["serverInfo"]["version"]
        .as_str()
        .context("Missing serverInfo.version")?
        .to_owned();
    open(&server, WARMUP_URI, "rust", "")?;
    request_lenses(&mut server, WARMUP_URI, &[], 1)?;
    close(&server, WARMUP_URI)?;
    server.shutdown()?;
    Ok(version)
}

/// Measures one input through the complete document lifecycle.
fn measure(
    binary: &Path,
    input: &Input,
    settle: Option<u64>,
    disk_cache: bool,
    context: &impl Fn() -> String,
) -> Result<Trial> {
    let mut server = Server::spawn(binary, disk_cache)?;
    let initialized = initialize(&mut server, disk_cache)?.timing;
    let startup = initialized.received.duration_since(server.spawned);

    open(&server, input.uri, input.name.language(), &input.text).context("Opening the document")?;
    let first = request_lenses(&mut server, input.uri, &input.comments, 1)
        .context("First CodeLens after open")?;
    let unchanged = request_lenses(&mut server, input.uri, &input.comments, 1)
        .context("CodeLens without edits")?;
    let edit_count = if disk_cache { DISK_EDITS } else { 1 };
    let mut edits = Vec::new();
    let mut last_response = first.received;
    for edit in 0..edit_count {
        if disk_cache {
            thread::sleep(DISK_PAUSE.saturating_sub(last_response.elapsed()));
        }
        let version = edit + 2;
        edit_document(&server, input, version, edit % 2 == 0)?;
        let reply = request_lenses(&mut server, input.uri, &input.comments, version)
            .with_context(|| format!("CodeLens after edit {}", edit + 1))?;
        edits.push(reply.elapsed);
        last_response = reply.received;
    }
    if disk_cache {
        thread::sleep(DISK_PAUSE.saturating_sub(last_response.elapsed()));
    }

    close(&server, input.uri).context("Closing the document")?;
    let closed = request_lenses(&mut server, input.uri, &[], edit_count + 1)
        .context("CodeLens after close")?;
    let peak = read_memory(server.pid(), Reading::Peak, context);
    let settled = match settle {
        Some(seconds) if cfg!(any(target_os = "linux", target_os = "macos")) => {
            thread::sleep(Duration::from_secs(seconds).saturating_sub(closed.received.elapsed()));
            read_memory(server.pid(), Reading::Current, context)
        }
        _ => None,
    };
    let cpu = server.shutdown().context("Shutting down the server")?;

    Ok(Trial {
        times: Times {
            startup,
            initialize: initialized.elapsed,
            first: first.elapsed,
            unchanged: unchanged.elapsed,
            closed: closed.elapsed,
        },
        edits,
        cpu,
        peak,
        settled,
    })
}

/// Alternates adding and removing one space outside the comments.
fn edit_document(server: &Server, input: &Input, version: i32, insert: bool) -> Result<()> {
    let mut end = input.edit;
    let text = if insert { " " } else { "" };
    if !insert {
        end.character += 1;
    }
    server
        .notify(
            "textDocument/didChange",
            json!({
                "textDocument": {"uri": input.uri, "version": version},
                "contentChanges": [{"range": {"start": input.edit, "end": end}, "text": text}]
            }),
        )
        .context("Editing one character")
}

/// Reports sampling errors without discarding successful timings.
fn read_memory(pid: u32, reading: Reading, context: &impl Fn() -> String) -> Option<u64> {
    match memory::sample(pid, reading) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("{}: {reading:?} memory unavailable: {error:#}", context());
            None
        }
    }
}

/// Starts a session with a mock provider and the given disk cache setting.
fn initialize(server: &mut Server, disk_cache: bool) -> Result<Reply> {
    let reply = server.request(
        "initialize",
        json!({
            "capabilities": {},
            "initializationOptions": {"provider": {"name": "mock"}, "disk_cache": {"enabled": disk_cache}}
        }),
    ).context("Initializing the server")?;
    ensure!(
        reply.result["serverInfo"]["name"] == "Translation LSP (Mock)",
        "The server did not initialize with the mock provider"
    );
    server
        .notify("initialized", json!({}))
        .context("Sending initialized")?;
    Ok(reply)
}

/// Opens a synthetic document without writing its source to disk.
fn open(server: &Server, uri: &str, language: &str, text: &str) -> Result<()> {
    server.notify(
        "textDocument/didOpen",
        json!({"textDocument": {"uri": uri, "languageId": language, "version": 1, "text": text}}),
    )
}

/// Closes the synthetic document.
fn close(server: &Server, uri: &str) -> Result<()> {
    server.notify(
        "textDocument/didClose",
        json!({"textDocument": {"uri": uri}}),
    )
}

/// Measures and checks a CodeLens response, then releases the decoded data.
fn request_lenses(
    server: &mut Server,
    uri: &str,
    expected: &[Range],
    version: i32,
) -> Result<Timing> {
    let reply = server.request(
        "textDocument/codeLens",
        json!({"textDocument": {"uri": uri}}),
    )?;
    check_lenses(reply.result, expected, version, uri)?;
    Ok(reply.timing)
}

/// Checks both commands and the full range of each expected comment.
fn check_lenses(result: Value, expected: &[Range], version: i32, uri: &str) -> Result<()> {
    let mut lenses: Vec<Lens> = from_value(result).context("Decoding CodeLenses")?;
    ensure!(
        lenses.len() == expected.len() * 2,
        "Expected {} CodeLenses, got {}",
        expected.len() * 2,
        lenses.len()
    );
    lenses.sort_unstable();
    let (pairs, _) = lenses.as_chunks::<2>();
    for ([translate, settings], range) in pairs.iter().zip(expected) {
        ensure!(
            translate.range == *range
                && matches!(translate.command, Command::Translate([Target { version: actual }]) if actual == version)
                && settings.range == *range
                && matches!(&settings.command, Command::Settings([document]) if document == uri),
            "Expected Translate and Settings CodeLenses at {range:?} in version {version}, got {translate:?} and {settings:?}"
        );
    }
    Ok(())
}

/// Prints timing and memory summaries for one input.
fn print_results(input: &Input, trials: &[Vec<Trial>], settle: Option<u64>, disk_cache: bool) {
    println!(
        "\n{} ({} bytes, {} CodeLenses)",
        input.name.language(),
        input.text.len(),
        input.comments.len() * 2
    );
    println!(
        "| Server | Startup to initialize | Initialize request | First CodeLens | No edit | After edit | After close |"
    );
    println!("| --- | --- | --- | --- | --- | --- | --- |");
    for (index, samples) in trials.iter().enumerate() {
        print!("| {} |", index + 1);
        let measurements: Vec<_> = samples
            .iter()
            .map(|trial| trial.times.milliseconds())
            .collect();
        for column in 0..4 {
            let stats = summarize(measurements.iter().map(|sample| sample[column]), 3);
            print!(" {stats} |");
        }
        let edits = summarize(
            samples
                .iter()
                .flat_map(|trial| &trial.edits)
                .map(|time| time.as_secs_f64() * 1_000.0),
            3,
        );
        let closed = summarize(measurements.iter().map(|sample| sample[4]), 3);
        println!(" {edits} | {closed} |");
    }

    if disk_cache {
        println!(
            "\nCPU time in seconds per trial.\n| Server | User | System |\n| --- | --- | --- |"
        );
        for (index, samples) in trials.iter().enumerate() {
            let usage = samples.iter().filter_map(|trial| trial.cpu);
            let user = summarize(usage.clone().map(|cpu| cpu.user), 2);
            let system = summarize(usage.map(|cpu| cpu.system), 2);
            println!("| {} | {user} | {system} |", index + 1);
        }
    }

    println!(
        "\nMemory: {}. Peak is recorded at the response after close.",
        memory::metric()
    );
    if let Some(seconds) = settle {
        println!(
            "| Server | Peak since launch | Peak samples | Current {seconds} s after close | Current samples |"
        );
        println!("| --- | --- | --- | --- | --- |");
    } else {
        println!("| Server | Peak since launch | Peak samples |");
        println!("| --- | --- | --- |");
    }
    for (index, samples) in trials.iter().enumerate() {
        let peaks = samples.iter().filter_map(|trial| trial.peak);
        let peak = summarize(peaks.clone().map(|bytes| bytes as f64 / MIB), 1);
        print!(
            "| {} | {peak} | {}/{} |",
            index + 1,
            peaks.count(),
            samples.len()
        );
        if settle.is_some() {
            let currents = samples.iter().filter_map(|trial| trial.settled);
            let current = summarize(currents.clone().map(|bytes| bytes as f64 / MIB), 1);
            print!(" {current} | {}/{} |", currents.count(), samples.len());
        }
        println!();
    }
}

/// Formats the median and range of the available samples.
fn summarize(values: impl Iterator<Item = f64>, digits: usize) -> String {
    let mut values: Vec<_> = values.collect();
    values.sort_unstable_by(f64::total_cmp);
    let Some(&min) = values.first() else {
        return "n/a".to_owned();
    };
    let max = values[values.len() - 1];
    let median = f64::midpoint(values[(values.len() - 1) / 2], values[values.len() / 2]);
    format!("{median:.digits$} [{min:.digits$}–{max:.digits$}]")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_servers_across_rounds() {
        let order = |count, round| candidate_order(count, round).collect::<Vec<_>>();
        assert_eq!(order(1, 3), [0]);
        assert_eq!(order(2, 0), [0, 1]);
        assert_eq!(order(2, 1), [1, 0]);
        assert_eq!(order(2, 2), [0, 1]);
        assert_eq!(order(3, 2), [2, 0, 1]);
    }

    #[test]
    fn summarizes_odd_even_and_missing_measurements() {
        assert_eq!(summarize([5.0, 2.0, 4.0].into_iter(), 1), "4.0 [2.0–5.0]");
        assert_eq!(summarize([3.0, 1.0].into_iter(), 1), "2.0 [1.0–3.0]");
        assert_eq!(summarize([].into_iter(), 1), "n/a");
    }

    #[test]
    fn requires_both_commands_at_each_generated_range() {
        let input = inputs::generate(Name::Rust);
        let ranges = &input.comments[..1];
        let lens = |range, command, arguments| json!({"range": range, "command": {"command": command, "arguments": arguments}});
        let translate = lens(
            ranges[0],
            "translation-lsp.translate-lens",
            json!([{"version": 1}]),
        );
        let settings = lens(ranges[0], "translation-lsp.menu", json!([input.uri]));
        let displaced = lens(
            input.comments[1],
            "translation-lsp.menu",
            json!([input.uri]),
        );

        let check = |result| check_lenses(result, ranges, 1, input.uri);
        check(json!([settings, translate])).unwrap();
        check_lenses(json!([]), &[], 1, input.uri).unwrap();
        assert!(check(json!([translate])).is_err());
        assert!(check(json!([translate, translate])).is_err());
        assert!(check(json!([translate, displaced])).is_err());
        assert!(check_lenses(json!([translate, settings]), ranges, 2, input.uri).is_err());
        assert!(check_lenses(Value::Null, &[], 1, input.uri).is_err());
    }
}

//! Memory readings for the measured server, in bytes.

use anyhow::Result;

#[cfg(any(target_os = "linux", target_os = "macos", test))]
use anyhow::{Context, ensure};

/// Selects one of the OS's memory readings for the server process.
#[derive(Clone, Copy, Debug)]
pub(super) enum Reading {
    Peak,
    Current,
}

/// Names the memory numbers shown in the results.
pub(super) fn metric() -> &'static str {
    if cfg!(target_os = "macos") {
        "macOS physical footprint"
    } else if cfg!(target_os = "linux") {
        "Linux resident set size (VmRSS and VmHWM)"
    } else {
        "Unavailable on this OS"
    }
}

/// Reads the macOS kernel footprint ledger through the system utility.
#[cfg(target_os = "macos")]
pub(super) fn sample(pid: u32, reading: Reading) -> Result<Option<u64>> {
    use std::{
        fs,
        process::{Command, Stdio},
        time::Duration,
    };

    use super::stdio::{Process, wait_for_exit};

    let dir = tempfile::tempdir()?;
    let output = dir.path().join("footprint.json");
    let mut process = Process::new(
        Command::new("/usr/bin/footprint")
            .args(["-p", &pid.to_string(), "-f", "bytes", "-j"])
            .arg(&output)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("Starting /usr/bin/footprint")?,
    );
    let status = wait_for_exit(&mut process, Duration::from_secs(5))?;
    ensure!(status.success(), "footprint exited with {status}");
    Ok(Some(parse_footprint(&fs::read(output)?, pid, reading)?))
}

/// Reads current and peak RSS from the Linux proc filesystem.
#[cfg(target_os = "linux")]
pub(super) fn sample(pid: u32, reading: Reading) -> Result<Option<u64>> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status"))?;
    Ok(Some(parse_status(&status, reading)?))
}

/// Allows timing runs where a memory reading is unavailable.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(super) fn sample(_pid: u32, _reading: Reading) -> Result<Option<u64>> {
    Ok(None)
}

/// Reads a byte count for the requested process from footprint JSON.
#[cfg(any(target_os = "macos", test))]
fn parse_footprint(output: &[u8], pid: u32, reading: Reading) -> Result<u64> {
    let document: serde_json::Value = serde_json::from_slice(output)?;
    ensure!(
        document["bytes per unit"] == 1,
        "Expected footprint in bytes"
    );
    let process = document["processes"]
        .as_array()
        .and_then(|processes| processes.iter().find(|process| process["pid"] == pid))
        .context("Missing server PID in footprint output")?;
    let field = match reading {
        Reading::Peak => "phys_footprint_peak",
        Reading::Current => "phys_footprint",
    };
    process["auxiliary"][field]
        .as_u64()
        .with_context(|| format!("Missing {field} in footprint output"))
}

/// Reads RSS values from proc status and converts KiB to bytes.
#[cfg(any(target_os = "linux", test))]
fn parse_status(status: &str, reading: Reading) -> Result<u64> {
    let field = match reading {
        Reading::Peak => "VmHWM:",
        Reading::Current => "VmRSS:",
    };
    let value = status
        .lines()
        .find_map(|line| line.strip_prefix(field))
        .with_context(|| format!("Missing {field} in process status"))?;
    let mut parts = value.split_whitespace();
    let size = parts.next().context("Missing RSS value")?.parse::<u64>()?;
    ensure!(
        parts.next() == Some("kB") && parts.next().is_none(),
        "Expected {field} in KiB"
    );
    size.checked_mul(1024).context("RSS value exceeds u64")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_requested_process_footprint_in_bytes() {
        let output = br#"{
            "bytes per unit":1,
            "processes":[
                {"pid":90,"auxiliary":{"phys_footprint_peak":1000}},
                {"pid":92,"auxiliary":{"phys_footprint":600,"phys_footprint_peak":1200}}
            ]
        }"#;
        assert_eq!(parse_footprint(output, 92, Reading::Current).unwrap(), 600);
        assert_eq!(parse_footprint(output, 92, Reading::Peak).unwrap(), 1200);
        assert_eq!(parse_footprint(output, 90, Reading::Peak).unwrap(), 1000);
        assert!(parse_footprint(output, 90, Reading::Current).is_err());
        assert!(parse_footprint(output, 91, Reading::Peak).is_err());
        assert!(parse_footprint(br#"{"bytes per unit":1024}"#, 92, Reading::Peak).is_err());
    }

    #[test]
    fn reads_linux_rss_and_peak_independently_of_other_fields() {
        let status = "VmHWM:\t128 kB\nVmSize: 400 kB\nVmRSS:\t96 kB\n";
        assert_eq!(parse_status(status, Reading::Current).unwrap(), 96 * 1024);
        assert_eq!(parse_status(status, Reading::Peak).unwrap(), 128 * 1024);
        assert_eq!(
            parse_status("VmHWM: 128 kB\n", Reading::Peak).unwrap(),
            128 * 1024
        );
        assert!(parse_status("VmRSS: 32 kB\n", Reading::Peak).is_err());
        assert!(parse_status("VmRSS: 32 MB\nVmHWM: 128 kB\n", Reading::Current).is_err());
    }
}

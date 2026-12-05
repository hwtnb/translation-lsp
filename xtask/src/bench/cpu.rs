//! User and system CPU time of the measured server, in seconds.

#[cfg(any(target_os = "linux", target_os = "macos", test))]
use anyhow::{Context, Result, ensure};

/// CPU time spent in user and system mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Usage {
    pub user: f64,
    pub system: f64,
}

/// Reads the server's accumulated CPU time before it exits.
#[cfg(target_os = "linux")]
pub(super) fn sample_linux(pid: u32) -> Result<Usage> {
    use std::{fs, process::Command, str};

    let ticks = Command::new("getconf").arg("CLK_TCK").output()?;
    ensure!(ticks.status.success(), "getconf CLK_TCK failed");
    let ticks_per_second = str::from_utf8(&ticks.stdout)?.trim().parse()?;
    let stat = fs::read_to_string(format!("/proc/{pid}/stat"))?;
    parse_linux_stat(&stat, ticks_per_second)
}

/// Reads utime and stime after the executable name and converts ticks to seconds.
#[cfg(any(target_os = "linux", test))]
fn parse_linux_stat(stat: &str, ticks_per_second: u64) -> Result<Usage> {
    ensure!(ticks_per_second > 0, "Invalid CLK_TCK");
    let (_, fields) = stat.rsplit_once(") ").context("Invalid proc stat")?;
    let mut fields = fields.split_whitespace().skip(11);
    let user: u64 = fields.next().context("Missing utime")?.parse()?;
    let system: u64 = fields.next().context("Missing stime")?.parse()?;
    Ok(Usage {
        user: user as f64 / ticks_per_second as f64,
        system: system as f64 / ticks_per_second as f64,
    })
}

/// Reads user and sys from the POSIX time output in the C locale.
#[cfg(any(target_os = "macos", test))]
pub(super) fn parse_time(output: &str) -> Result<Usage> {
    let read = |label: &str| -> Result<f64> {
        let seconds: f64 = output
            .lines()
            .find_map(|line| line.strip_prefix(label))
            .with_context(|| format!("Missing {label:?} in time output"))?
            .trim()
            .parse()?;
        ensure!(seconds.is_finite() && seconds >= 0.0, "Invalid CPU time");
        Ok(seconds)
    };
    Ok(Usage {
        user: read("user ")?,
        system: read("sys ")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_process_ticks_after_a_name_with_spaces_and_parentheses() {
        let stat = "42 (server with ) in it) S 1 2 3 4 5 6 7 8 9 10 120 35 3 4";
        assert_eq!(
            parse_linux_stat(stat, 100).unwrap(),
            Usage {
                user: 1.2,
                system: 0.35
            }
        );
        assert!(parse_linux_stat(stat, 0).is_err());
        assert!(parse_linux_stat("42 (short) S 1 2", 100).is_err());
    }

    #[test]
    fn reads_user_and_system_time_separately_from_wall_time() {
        assert_eq!(
            parse_time("real 9.84\nuser 1.20\nsys 0.35\n").unwrap(),
            Usage {
                user: 1.2,
                system: 0.35
            }
        );
        assert!(parse_time("real 1.23\nuser 0.1\n").is_err());
        assert!(parse_time("user NaN\nsys 0.1\n").is_err());
    }
}

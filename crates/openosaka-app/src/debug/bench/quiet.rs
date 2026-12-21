//! Whether the machine is quiet enough to trust a measurement: other work on the cores adds to the times a bench
//! reports, and nothing in the numbers says so. The check samples the CPU time counters of Linux twice; elsewhere it
//! says nothing.
use std::{fs, thread, time::Duration};

/// How long the two samples are apart. Source: long enough for the counters (ticks of 10 ms) to move by a share that
/// means something, short enough not to delay a run noticeably.
const SAMPLE: Duration = Duration::from_millis(250);

/// The share of the cores' time that other work may take before a bench warns. Source: the tool's own choice, far
/// under what a parallel build or test run takes (every core), and above the noise of an idle desktop.
const BUSY_WARN_PERCENT: f64 = 25.0;

/// The CPU time counters of all cores together, in clock ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cpu {
    /// Time not spent idle or waiting for I/O.
    busy: u64,
    total: u64,
}

/// The `cpu` line of `/proc/stat`: user, nice, system, idle, iowait, irq, softirq, steal. The guest times are already
/// part of user and nice.
fn parse_cpu_line(text: &str) -> Option<Cpu> {
    let line = text.lines().find(|line| line.starts_with("cpu "))?;
    let fields: Vec<u64> =
        line.split_whitespace().skip(1).take(8).map(|field| field.parse().ok()).collect::<Option<_>>()?;
    let [user, nice, system, idle, iowait, irq, softirq, steal] = fields.try_into().ok()?;
    let total = user + nice + system + idle + iowait + irq + softirq + steal;
    Some(Cpu { busy: total - idle - iowait, total })
}

/// The share of the time between two samples that the cores were busy, in percent; `None` when no time passed.
fn busy_percent(before: Cpu, after: Cpu) -> Option<f64> {
    let total = after.total.checked_sub(before.total).filter(|total| *total > 0)?;
    let busy = after.busy.saturating_sub(before.busy);
    Some(100.0 * busy as f64 / total as f64)
}

fn sample() -> Option<Cpu> {
    parse_cpu_line(&fs::read_to_string("/proc/stat").ok()?)
}

/// How busy the cores are right now, in percent, measured over a short wait; `None` where `/proc/stat` is unavailable.
pub(super) fn busy_now() -> Option<f64> {
    let before = sample()?;
    thread::sleep(SAMPLE);
    busy_percent(before, sample()?)
}

/// Warns on stderr when other work takes a noticeable share of the cores, since the figures then include it.
pub(super) fn warn_if_busy() {
    if let Some(busy) = busy_now().filter(|busy| *busy >= BUSY_WARN_PERCENT) {
        openosaka_runtime::warning!(
            "tools",
            "the cores are {busy:.0}% busy with other work; the timings include it, so measure again when the machine is quiet"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROC_STAT: &str = "cpu  100 20 30 800 40 5 5 0 0 0\ncpu0 50 10 15 400 20 2 3 0 0 0\nintr 12345\n";

    #[test]
    fn the_cpu_line_gives_busy_and_total_without_idle_or_io_wait() {
        let cpu = parse_cpu_line(PROC_STAT).unwrap();
        assert_eq!(cpu, Cpu { busy: 160, total: 1000 });
        assert_eq!(parse_cpu_line("intr 1\n"), None);
        assert_eq!(parse_cpu_line("cpu  1 2 3\n"), None, "a short line is not a reading");
    }

    #[test]
    fn busy_is_the_share_of_the_time_between_two_samples() {
        let (before, after) = (Cpu { busy: 100, total: 1000 }, Cpu { busy: 150, total: 1200 });
        assert_eq!(busy_percent(before, after), Some(25.0));
        assert_eq!(busy_percent(before, before), None, "no time passed");
        assert_eq!(busy_percent(after, before), None, "a counter that went backwards is not a reading");
    }
}

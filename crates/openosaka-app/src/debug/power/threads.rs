//! Where a process's wakeups come from: context switches and CPU time per thread, from `/proc/<pid>/task/<tid>`.
//!
//! The thread's `comm` names it: the threads of this project carry a name of their own (`osaka-pass` runs the
//! simulation, the main thread is the event loop that presents), the rest belong to the graphics driver, wgpu or the
//! audio stack. A thread that exits keeps its last reading. A thread known to be born during the run is counted from
//! zero; when its start tick equals the initial uptime tick, its first reading is the baseline because its birth order
//! is unknowable at that resolution. Threads missed entirely between samples cannot be counted.

use std::{collections::BTreeMap, fs, path::Path};

use serde_json::{Value, json};

use super::{
    per_second,
    process::{USER_HZ, parse_stat_nice, parse_stat_start_time, parse_stat_ticks, parse_status},
};

/// What the kernel counted for one thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Counters {
    voluntary: u64,
    nonvoluntary: u64,
    /// `utime + stime` in [`USER_HZ`] ticks.
    ticks: u64,
}

/// One thread: its name and its first and latest readings.
struct Thread {
    name: String,
    /// The nice value at the latest reading (`0` when `stat` could not be read).
    nice: i32,
    first: Counters,
    last: Counters,
}

/// What every thread of a process did over a run.
#[derive(Default)]
pub(super) struct Threads {
    threads: BTreeMap<(u32, u64), Thread>,
    /// Boot-time clock ticks at the initial sample, when `/proc/uptime` was readable.
    started: Option<f64>,
    sampled: bool,
}

/// What one thread did per second over the run.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ThreadFigure {
    pub(super) tid: u32,
    /// The thread's `comm`; the main thread (`tid` equals the process id) is marked.
    pub(super) name: String,
    /// The nice value at the latest reading: a background thread of the project runs above `0`.
    pub(super) nice: i32,
    pub(super) voluntary_per_s: f64,
    pub(super) nonvoluntary_per_s: f64,
    pub(super) cpu_percent: f64,
}

impl ThreadFigure {
    /// Context switches per second, voluntary and not.
    pub(super) fn wakeups_per_s(&self) -> f64 {
        self.voluntary_per_s + self.nonvoluntary_per_s
    }

    /// The figure as a JSON object.
    pub(super) fn value(&self) -> Value {
        json!({
            "tid": self.tid,
            "name": self.name,
            "wakeups_per_s": self.wakeups_per_s(),
            "nice": self.nice,
            "voluntary_per_s": self.voluntary_per_s,
            "nonvoluntary_per_s": self.nonvoluntary_per_s,
            "cpu_percent": self.cpu_percent,
        })
    }
}

impl Threads {
    /// Reads every live thread of process `pid` under `proc`. A thread that exits while the directory is walked, and a
    /// process that is gone, read as nothing.
    pub(super) fn sample(&mut self, proc: &Path, pid: u32) {
        if !self.sampled {
            self.started = fs::read_to_string(proc.join("uptime"))
                .ok()
                .and_then(|uptime| uptime.split_whitespace().next()?.parse::<f64>().ok())
                .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
                .map(|seconds| (seconds * USER_HZ).round());
            self.sampled = true;
        }
        let Ok(tasks) = fs::read_dir(proc.join(pid.to_string()).join("task")) else { return };
        for task in tasks.filter_map(Result::ok) {
            let Ok(tid) = task.file_name().to_string_lossy().parse::<u32>() else { continue };
            let directory = task.path();
            let Ok(status) = fs::read_to_string(directory.join("status")) else { continue };
            let status = parse_status(&status);
            let stat = fs::read_to_string(directory.join("stat")).ok();
            let ticks = stat.as_deref().and_then(parse_stat_ticks);
            let nice = stat.as_deref().and_then(parse_stat_nice).unwrap_or(0);
            let Some(start_time) = stat.as_deref().and_then(parse_stat_start_time) else { continue };
            let name = fs::read_to_string(directory.join("comm"))
                .map_or_else(|_| "?".to_owned(), |text| text.trim_end_matches('\n').to_owned());
            let now = Counters {
                voluntary: status.voluntary.unwrap_or(0),
                nonvoluntary: status.nonvoluntary.unwrap_or(0),
                ticks: ticks.unwrap_or(0),
            };
            match self.threads.get_mut(&(tid, start_time)) {
                Some(thread) => {
                    (thread.last, thread.nice) = (now, nice);
                    if name != "?" {
                        thread.name = name;
                    }
                }
                None => {
                    // Both `/proc/uptime` and `starttime` have clock-tick resolution; equality is ambiguous.
                    let born_during_run = self.started.is_some_and(|started| start_time as f64 > started);
                    let first = if born_during_run { Counters::default() } else { now };
                    self.threads.insert((tid, start_time), Thread { name, nice, first, last: now });
                }
            }
        }
    }

    /// Total wakeup rates of observed thread lifetimes, including threads that have exited.
    pub(super) fn wakeup_rates(&self, seconds: f64) -> Option<(f64, f64)> {
        if self.threads.is_empty() {
            return None;
        }
        let (voluntary, nonvoluntary) =
            self.threads.values().fold((0_u64, 0_u64), |(voluntary, nonvoluntary), thread| {
                (
                    voluntary.saturating_add(thread.last.voluntary.saturating_sub(thread.first.voluntary)),
                    nonvoluntary.saturating_add(thread.last.nonvoluntary.saturating_sub(thread.first.nonvoluntary)),
                )
            });
        Some((per_second(voluntary as f64, seconds), per_second(nonvoluntary as f64, seconds)))
    }

    /// The threads' figures over `seconds`, busiest waker first.
    pub(super) fn figures(&self, pid: u32, seconds: f64) -> Vec<ThreadFigure> {
        let mut figures: Vec<ThreadFigure> = self
            .threads
            .iter()
            .map(|(&(tid, _), thread)| ThreadFigure {
                tid,
                name: if tid == pid { format!("{} (main)", thread.name) } else { thread.name.clone() },
                nice: thread.nice,
                voluntary_per_s: per_second(
                    thread.last.voluntary.saturating_sub(thread.first.voluntary) as f64,
                    seconds,
                ),
                nonvoluntary_per_s: per_second(
                    thread.last.nonvoluntary.saturating_sub(thread.first.nonvoluntary) as f64,
                    seconds,
                ),
                cpu_percent: per_second(thread.last.ticks.saturating_sub(thread.first.ticks) as f64 / USER_HZ, seconds)
                    * 100.0,
            })
            .collect();
        figures.sort_by(|a, b| b.wakeups_per_s().total_cmp(&a.wakeups_per_s()).then(a.tid.cmp(&b.tid)));
        figures
    }
}

/// How many threads the text report lists before it sums the rest.
const LISTED: usize = 12;

/// The lines of the per-thread table: the busiest wakers, then the sum of the rest.
pub(super) fn lines(threads: &[ThreadFigure]) -> Vec<String> {
    let mut lines = vec!["threads (wakeups per second, cpu % of one core, nice value):".to_owned()];
    for thread in threads.iter().take(LISTED) {
        lines.push(format!(
            "  {:>7} {:<22} {:>7.1} wakeups/s (voluntary {:.1}, nonvoluntary {:.1}), {:.1} % cpu, nice {}",
            thread.tid,
            thread.name,
            thread.wakeups_per_s(),
            thread.voluntary_per_s,
            thread.nonvoluntary_per_s,
            thread.cpu_percent,
            thread.nice
        ));
    }
    if let Some(rest) = threads.get(LISTED..).filter(|rest| !rest.is_empty()) {
        lines.push(format!(
            "  and {} more threads: {:.1} wakeups/s, {:.1} % cpu",
            rest.len(),
            rest.iter().map(ThreadFigure::wakeups_per_s).sum::<f64>(),
            rest.iter().map(|thread| thread.cpu_percent).sum::<f64>()
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use openosaka_testkit::Scratch;

    use super::*;

    /// Writes thread `tid` of process 7 under `proc`.
    fn thread(proc: &Path, tid: u32, name: &str, voluntary: u64, nonvoluntary: u64, ticks: u64) {
        let directory = proc.join(format!("7/task/{tid}"));
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("comm"), format!("{name}\n")).unwrap();
        fs::write(
            directory.join("status"),
            format!("voluntary_ctxt_switches:\t{voluntary}\nnonvoluntary_ctxt_switches:\t{nonvoluntary}\n"),
        )
        .unwrap();
        fs::write(
            directory.join("stat"),
            format!("{tid} ({name}) S 1 7 7 0 -1 0 0 0 0 0 {ticks} 0 0 0 20 0 1 0 1 0 0\n"),
        )
        .unwrap();
    }

    #[test]
    fn each_thread_gets_its_own_wakeups_and_cpu_and_the_busiest_comes_first() {
        let scratch = Scratch::new("power-threads");
        thread(&scratch, 7, "openosaka-wallp", 100, 0, 10);
        thread(&scratch, 8, "osaka-pass", 1000, 10, 50);
        let mut threads = Threads::default();
        threads.sample(&scratch, 7);
        thread(&scratch, 7, "openosaka-wallp", 200, 0, 20);
        thread(&scratch, 8, "osaka-pass", 1120, 10, 150);
        threads.sample(&scratch, 7);

        let figures = threads.figures(7, 2.0);
        let names: Vec<&str> = figures.iter().map(|figure| figure.name.as_str()).collect();
        assert_eq!(names, ["osaka-pass", "openosaka-wallp (main)"]);
        assert_eq!((figures[0].tid, figures[0].voluntary_per_s, figures[0].nonvoluntary_per_s), (8, 60.0, 0.0));
        assert!((figures[0].cpu_percent - 50.0).abs() < 1e-9, "100 ticks of 100 Hz in 2 s");
        assert_eq!(figures[1].wakeups_per_s(), 50.0);
    }

    #[test]
    fn exited_threads_keep_their_last_reading_and_late_threads_count_from_birth() {
        let scratch = Scratch::new("power-threads-exit");
        fs::write(scratch.join("uptime"), "0.01 0.00\n").unwrap();
        thread(&scratch, 7, "main", 0, 0, 0);
        thread(&scratch, 8, "short", 0, 0, 0);
        let mut threads = Threads::default();
        threads.sample(&scratch, 7);
        thread(&scratch, 8, "short", 40, 0, 0);
        thread(&scratch, 9, "late", 500, 0, 0);
        fs::write(scratch.join("7/task/9/stat"), "9 (late) S 1 7 7 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 2 0 0\n").unwrap();
        threads.sample(&scratch, 7);
        fs::remove_dir_all(scratch.join("7/task/8")).unwrap();
        thread(&scratch, 9, "late", 520, 0, 0);
        fs::write(scratch.join("7/task/9/stat"), "9 (late) S 1 7 7 0 -1 0 0 0 0 0 0 0 0 0 20 0 1 0 2 0 0\n").unwrap();
        threads.sample(&scratch, 7);

        let figures = threads.figures(7, 1.0);
        let wakeups = |name: &str| figures.iter().find(|figure| figure.name == name).map(ThreadFigure::wakeups_per_s);
        assert_eq!(wakeups("short"), Some(40.0), "the exited thread's work stays");
        assert_eq!(wakeups("late"), Some(520.0), "include work before its first reading");
        assert_eq!(threads.wakeup_rates(1.0), Some((560.0, 0.0)));
    }

    #[test]
    fn unreadable_existing_thread_does_not_count_wakeups_before_measurement() {
        let scratch = Scratch::new("power-unreadable-thread");
        fs::write(scratch.join("uptime"), "10.00 0.00\n").unwrap();
        thread(&scratch, 7, "main", 0, 0, 0);
        thread(&scratch, 8, "existing", 400, 30, 0);
        fs::remove_file(scratch.join("7/task/8/status")).unwrap();
        let mut threads = Threads::default();
        threads.sample(&scratch, 7);
        thread(&scratch, 8, "existing", 500, 40, 0);
        threads.sample(&scratch, 7);
        thread(&scratch, 8, "existing", 520, 43, 0);
        threads.sample(&scratch, 7);
        assert_eq!(threads.wakeup_rates(1.0), Some((20.0, 3.0)));
        let figure = threads.figures(7, 1.0).into_iter().find(|figure| figure.tid == 8).unwrap();
        assert_eq!((figure.voluntary_per_s, figure.nonvoluntary_per_s), (20.0, 3.0));
    }

    #[test]
    fn threads_starting_in_the_initial_tick_use_the_first_reading_as_baseline() {
        let scratch = Scratch::new("power-same-tick");
        fs::write(scratch.join("uptime"), "0.01 0.00\n").unwrap();
        thread(&scratch, 7, "main", 0, 0, 0);
        thread(&scratch, 8, "unreadable", 100, 10, 0);
        fs::remove_file(scratch.join("7/task/8/status")).unwrap();
        let mut threads = Threads::default();
        threads.sample(&scratch, 7);
        thread(&scratch, 8, "unreadable", 120, 12, 0);
        thread(&scratch, 9, "new", 200, 20, 0);
        threads.sample(&scratch, 7);
        thread(&scratch, 8, "unreadable", 125, 13, 0);
        thread(&scratch, 9, "new", 207, 22, 0);
        threads.sample(&scratch, 7);
        assert_eq!(threads.wakeup_rates(1.0), Some((12.0, 3.0)));
    }

    #[test]
    fn missing_boot_clock_uses_first_reading_as_the_baseline() {
        let scratch = Scratch::new("power-no-uptime");
        thread(&scratch, 7, "main", 0, 0, 0);
        let mut threads = Threads::default();
        threads.sample(&scratch, 7);
        thread(&scratch, 8, "unknown", 500, 10, 0);
        threads.sample(&scratch, 7);
        thread(&scratch, 8, "unknown", 520, 12, 0);
        threads.sample(&scratch, 7);
        assert_eq!(threads.wakeup_rates(1.0), Some((20.0, 2.0)));
    }

    #[test]
    fn a_process_that_is_gone_has_no_threads() {
        let scratch = Scratch::new("power-threads-gone");
        let mut threads = Threads::default();
        threads.sample(&scratch, 99);
        assert!(threads.figures(99, 1.0).is_empty());
    }

    #[test]
    fn a_threads_nice_value_is_read_and_listed() {
        let scratch = Scratch::new("power-threads-nice");
        thread(&scratch, 7, "main", 0, 0, 0);
        thread(&scratch, 8, "osaka-pass", 0, 0, 0);
        // Priority 25, nice 5 (fields 18 and 19), and a command name that holds a parenthesis.
        fs::write(scratch.join("7/task/8/stat"), "8 (osaka (pass) S 1 7 7 0 -1 0 0 0 0 0 0 0 0 0 25 5 1 0 1 0 0\n")
            .unwrap();
        let mut threads = Threads::default();
        threads.sample(&scratch, 7);

        let figures = threads.figures(7, 1.0);
        let nice = |name: &str| figures.iter().find(|figure| figure.name.starts_with(name)).map(|figure| figure.nice);
        assert_eq!((nice("osaka-pass"), nice("main")), (Some(5), Some(0)));
        assert!(lines(&figures).iter().any(|line| line.contains("osaka-pass") && line.ends_with("nice 5")));
    }
}

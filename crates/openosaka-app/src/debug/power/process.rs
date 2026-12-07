//! What the kernel counts for one process: CPU time, context switches and resident memory, from `/proc/<pid>`.
//!
//! `stat` carries the CPU time of the whole process (every thread, exited ones too). `status` carries the memory of the
//! whole process but the context switches of one thread only, so those are summed over `task/*/status`. The run uses
//! per-thread histories for wakeup rates when available; the summed counter is its fallback. There is no `/proc` on
//! Windows and macOS, so every read is then unavailable.

use std::{fs, path::Path};

use super::Unavailable;

/// The kernel's `USER_HZ`: the unit of `utime` and `stime` in `/proc/<pid>/stat`. `sysconf(_SC_CLK_TCK)` returns 100 on
/// every Linux architecture (it is fixed in the userspace ABI, whatever the kernel's tick rate).
pub(super) const USER_HZ: f64 = 100.0;

/// The fields of `/proc/<pid>/status` this tool reads; `None` when the line is missing (a kernel thread has no memory).
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Status {
    pub(super) voluntary: Option<u64>,
    pub(super) nonvoluntary: Option<u64>,
    pub(super) rss_kib: Option<u64>,
    pub(super) peak_kib: Option<u64>,
}

/// One reading of a process: counters that only grow (but see the module note) and its memory now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Snapshot {
    pub(super) voluntary: u64,
    pub(super) nonvoluntary: u64,
    /// `utime + stime` in [`USER_HZ`] ticks.
    pub(super) ticks: u64,
    pub(super) rss_kib: u64,
    /// `VmHWM`, the kernel's own peak of the resident set.
    pub(super) peak_kib: u64,
}

/// The number after `key:` on a line of a `status` file.
fn field(text: &str, key: &str) -> Option<u64> {
    let value = text.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))?;
    value.split_whitespace().next()?.parse().ok()
}

/// Parses the text of a `/proc/<pid>/status` (or `task/<tid>/status`) file.
pub(super) fn parse_status(text: &str) -> Status {
    Status {
        voluntary: field(text, "voluntary_ctxt_switches"),
        nonvoluntary: field(text, "nonvoluntary_ctxt_switches"),
        rss_kib: field(text, "VmRSS"),
        peak_kib: field(text, "VmHWM"),
    }
}

/// The resident memory of a process split by what backs it, from `status`: anonymous pages (the heap, stacks and
/// driver allocations), file-backed pages (the executable and the libraries it mapped) and shared memory. A field the
/// kernel does not report (the split needs Linux 4.5) is `0`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Resident {
    /// `VmRSS`.
    pub(crate) total_kib: u64,
    /// `RssAnon`.
    pub(crate) anon_kib: u64,
    /// `RssFile`.
    pub(crate) file_kib: u64,
    /// `RssShmem`.
    pub(crate) shmem_kib: u64,
    /// `VmHWM`, the peak of `total_kib`.
    pub(crate) peak_kib: u64,
}

/// The resident memory in a `status` text; `None` when it has no `VmRSS` line.
pub(super) fn parse_resident(text: &str) -> Option<Resident> {
    Some(Resident {
        total_kib: field(text, "VmRSS")?,
        anon_kib: field(text, "RssAnon").unwrap_or(0),
        file_kib: field(text, "RssFile").unwrap_or(0),
        shmem_kib: field(text, "RssShmem").unwrap_or(0),
        peak_kib: field(text, "VmHWM").unwrap_or(0),
    })
}

/// `utime + stime` of a `/proc/<pid>/stat` line. The command name (field 2) sits in parentheses and may hold spaces and
/// parentheses, so the fields count from the last `)`: `state` is field 3, `utime` 14 and `stime` 15.
pub(super) fn parse_stat_ticks(text: &str) -> Option<u64> {
    let (_, rest) = text.rsplit_once(')')?;
    let mut fields = rest.split_whitespace();
    let utime: u64 = fields.nth(14 - 3)?.parse().ok()?;
    let stime: u64 = fields.next()?.parse().ok()?;
    utime.checked_add(stime)
}

/// The nice value of a `/proc/<pid>/stat` line (field 19, counted from the last `)` like [`parse_stat_ticks`]).
pub(super) fn parse_stat_nice(text: &str) -> Option<i32> {
    let (_, rest) = text.rsplit_once(')')?;
    rest.split_whitespace().nth(19 - 3)?.parse().ok()
}

/// The thread start time in clock ticks since boot (`stat` field 22).
pub(super) fn parse_stat_start_time(text: &str) -> Option<u64> {
    let (_, rest) = text.rsplit_once(')')?;
    rest.split_whitespace().nth(22 - 3)?.parse().ok()
}

/// Reads `path`; on platforms without `/proc`, the error explains why process figures are unavailable.
fn read(path: &Path) -> Result<String, Unavailable> {
    fs::read_to_string(path).map_err(|error| {
        let platform =
            if cfg!(target_os = "linux") { "" } else { " (process figures are read from /proc, which only Linux has)" };
        Unavailable(format!("cannot read {}: {error}{platform}", path.display()))
    })
}

/// The counters of process `pid` under `proc` (`/proc`).
pub(super) fn read_process(proc: &Path, pid: u32) -> Result<Snapshot, Unavailable> {
    let directory = proc.join(pid.to_string());
    let status = parse_status(&read(&directory.join("status"))?);
    let stat = read(&directory.join("stat"))?;
    let ticks = parse_stat_ticks(&stat)
        .ok_or_else(|| Unavailable(format!("unreadable {}", directory.join("stat").display())))?;
    let (mut voluntary, mut nonvoluntary) = (0, 0);
    if let Ok(tasks) = fs::read_dir(directory.join("task")) {
        for task in tasks.filter_map(Result::ok) {
            // A thread that exits while the directory is walked is simply not counted.
            let Ok(text) = fs::read_to_string(task.path().join("status")) else { continue };
            let task = parse_status(&text);
            voluntary += task.voluntary.unwrap_or(0);
            nonvoluntary += task.nonvoluntary.unwrap_or(0);
        }
    } else {
        (voluntary, nonvoluntary) = (status.voluntary.unwrap_or(0), status.nonvoluntary.unwrap_or(0));
    }
    Ok(Snapshot {
        voluntary,
        nonvoluntary,
        ticks,
        rss_kib: status.rss_kib.unwrap_or(0),
        peak_kib: status.peak_kib.unwrap_or(0),
    })
}

#[cfg(test)]
mod tests {
    use openosaka_testkit::Scratch;

    use super::*;

    const STATUS: &str = "Name:\topenosaka\nVmHWM:\t  204800 kB\nVmRSS:\t  102400 kB\nThreads:\t3\n\
                          voluntary_ctxt_switches:\t120\nnonvoluntary_ctxt_switches:\t7\n";

    #[test]
    fn status_gives_memory_and_both_kinds_of_context_switch() {
        assert_eq!(
            parse_status(STATUS),
            Status { voluntary: Some(120), nonvoluntary: Some(7), rss_kib: Some(102_400), peak_kib: Some(204_800) }
        );
        assert_eq!(parse_status("Name:\tkthreadd\n"), Status::default());
    }

    #[test]
    fn resident_memory_is_split_by_what_backs_it() {
        let status = "VmHWM:\t 300 kB\nVmRSS:\t 200 kB\nRssAnon:\t 120 kB\nRssFile:\t 70 kB\nRssShmem:\t 10 kB\n";
        assert_eq!(
            parse_resident(status),
            Some(Resident { total_kib: 200, anon_kib: 120, file_kib: 70, shmem_kib: 10, peak_kib: 300 })
        );
        assert_eq!(parse_resident("Name:\tkthreadd\n"), None);
        assert_eq!(parse_resident("VmRSS:\t 5 kB\n").map(|resident| resident.anon_kib), Some(0));
    }

    #[test]
    fn stat_ticks_survive_a_command_name_with_spaces_and_parentheses() {
        // pid (comm) state ppid pgrp session tty tpgid flags minflt cminflt majflt cmajflt utime stime ...
        let stat = "42 (open osaka (x)) S 1 42 42 0 -1 4194304 100 0 0 0 250 50 0 0 20 0 3 0 1000 0 0";
        assert_eq!(parse_stat_ticks(stat), Some(300));
        assert_eq!(parse_stat_ticks("42 (short) S 1"), None);
        assert_eq!(parse_stat_ticks("no parentheses"), None);
    }

    #[test]
    fn context_switches_are_summed_over_every_thread() {
        let scratch = Scratch::new("proc-threads");
        let process = scratch.join("7");
        fs::create_dir_all(process.join("task/7")).unwrap();
        fs::create_dir_all(process.join("task/8")).unwrap();
        // The main thread's own status carries one thread's switches only.
        fs::write(process.join("status"), STATUS).unwrap();
        fs::write(process.join("stat"), "7 (x) S 1 7 7 0 -1 0 0 0 0 0 10 5 0 0 20 0 2 0 1 0 0").unwrap();
        fs::write(process.join("task/7/status"), STATUS).unwrap();
        fs::write(process.join("task/8/status"), "voluntary_ctxt_switches:\t30\nnonvoluntary_ctxt_switches:\t3\n")
            .unwrap();
        let snapshot = read_process(&scratch, 7).unwrap();
        assert_eq!(
            snapshot,
            Snapshot { voluntary: 150, nonvoluntary: 10, ticks: 15, rss_kib: 102_400, peak_kib: 204_800 }
        );
    }

    #[test]
    fn a_process_that_is_gone_is_unavailable() {
        let scratch = Scratch::new("proc-gone");
        let gone = read_process(&scratch, 99).unwrap_err();
        assert!(gone.0.contains("cannot read"), "{}", gone.0);
    }
}

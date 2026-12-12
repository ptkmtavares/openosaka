//! A blocking handle on the world thread, for the debug commands that run on the main thread (`debug run`, replay,
//! trace, capture). The MCP server keeps its own asynchronous path to the same thread.
use std::{io, sync::mpsc, thread::JoinHandle};

use tokio::sync::oneshot;

use super::engine::{self, Job, Jobs, Output, Request, Setup};

/// The world thread and the way to call it. Dropping the client ends the running world (publishing its profile when
/// it has one) and joins the thread.
pub(super) struct Client {
    /// Taken in `drop`: the thread ends when the last sender is gone.
    jobs: Option<Jobs>,
    thread: Option<JoinHandle<()>>,
}

impl Client {
    /// Starts the world thread; no world exists until a `world_start` request.
    pub(super) fn start(setup: Setup) -> io::Result<Self> {
        let (jobs, requests) = mpsc::channel();
        let thread = engine::spawn(setup, requests)?;
        Ok(Self { jobs: Some(jobs), thread: Some(thread) })
    }

    /// Sends `request` to the world thread and waits for the answer. A refusal or failure is the `Err` message.
    pub(super) fn call(&self, request: Request) -> Result<Output, String> {
        let (reply, answer) = oneshot::channel();
        let jobs = self.jobs.as_ref().ok_or("the world thread has ended")?;
        jobs.send(Job { request, reply }).map_err(|_| "the world thread has ended")?;
        answer.blocking_recv().map_err(|_| "the world thread ended before answering".to_owned())?
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        drop(self.jobs.take());
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            openosaka_runtime::warning!("tools", "openosaka: the world thread panicked");
        }
    }
}

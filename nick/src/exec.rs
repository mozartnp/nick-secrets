//! A child with a time limit, in a process group of its own (NS-105: taken out of the executor of
//! snapshot.rs, NS-104, without changing it, so the git of the repetition runs the same way). The
//! callers build the `Command` (the program, its arguments and environment); here it only runs.

use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// What a captured child gave back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Captured {
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Why a child did not give an exit.
#[derive(Debug)]
pub(crate) enum Error {
    /// It could not start.
    Spawn(std::io::Error),
    /// It passed the time limit (or was cancelled): its whole group got SIGKILL.
    TimedOut,
}

/// How a child waited by `wait` ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Waited {
    Exited(ExitStatus),
    /// Past the deadline: the group got SIGKILL and the child was reaped.
    TimedOut,
    /// `cancel` was set: the group got SIGKILL and the child was reaped.
    Cancelled,
}

/// SIGKILL to the whole process group of `child` (its own: `process_group(0)`), then reaped.
pub(crate) fn kill_group(child: &mut Child) {
    let group = nix::unistd::Pid::from_raw(child.id() as i32);
    let _ = nix::sys::signal::killpg(group, nix::sys::signal::Signal::SIGKILL);
    let _ = child.wait();
}

/// Waits for `child` (started in a group of its own) until `deadline`, looking every `poll` at
/// its exit and at `cancel`. Past the deadline, or with `cancel` set, the whole group gets SIGKILL.
pub(crate) fn wait(
    child: &mut Child,
    deadline: Instant,
    poll: Duration,
    cancel: Option<&AtomicBool>,
) -> Waited {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Waited::Exited(status),
            Ok(None) if cancel.is_some_and(|c| c.load(Ordering::SeqCst)) => {
                kill_group(child);
                return Waited::Cancelled;
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(poll),
            _ => {
                kill_group(child);
                return Waited::TimedOut;
            }
        }
    }
}

/// Runs `command` in a process group of its own, with `input` written to its stdin by a thread
/// (null without it), its stdout and stderr drained by threads while it runs (a list of files may
/// be larger than a pipe). Past `deadline` the whole group gets SIGKILL (`Error::TimedOut`).
pub(crate) fn run_captured(
    mut command: Command,
    input: Option<Vec<u8>>,
    deadline: Instant,
) -> Result<Captured, Error> {
    command
        .process_group(0)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(Error::Spawn)?;
    if let (Some(mut stdin), Some(input)) = (child.stdin.take(), input) {
        std::thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
    }
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let stdout = drain(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let stderr = drain(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    match wait(&mut child, deadline, Duration::from_millis(5), None) {
        Waited::Exited(status) => Ok(Captured {
            code: status.code(),
            stdout: stdout.join().unwrap_or_default(),
            stderr: stderr.join().unwrap_or_default(),
        }),
        // The readers end when the last holder of the pipes dies; never waited for.
        Waited::TimedOut | Waited::Cancelled => Err(Error::TimedOut),
    }
}

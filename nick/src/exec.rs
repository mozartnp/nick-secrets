//! A child with a time limit, in a process group of its own (NS-105: taken out of the executor of
//! snapshot.rs, NS-104, without changing it, so the git of the repetition runs the same way). The
//! callers build the `Command` (the program, its arguments and environment); here it only runs.

use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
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
    /// `cancel` was already set (`run_logged`): it never started.
    Cancelled,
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

/// How a child of `run_logged` ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Logged {
    pub waited: Waited,
    /// Whether the output went past `cap`: the log lacks a part of it.
    pub truncated: bool,
    /// The output could not be read, or written in the log: a part of it is lost.
    pub failure: Option<String>,
    pub elapsed: Duration,
}

/// How long the reader of `run_logged` may go on after the child exits: a process it left behind
/// may hold the output open. Past it, the rest of the group gets SIGKILL.
const LEFTOVER_LIMIT: Duration = Duration::from_secs(1);

/// Runs `command` in a process group of its own with no stdin, its stdout and stderr in one pipe
/// (so in the order they were written), drained by a thread: up to `cap` bytes go to `sink`, the
/// rest is discarded (the child never stops at a full pipe), and `on_output` gets every piece.
/// Past `deadline`, or with `cancel` set, the whole group gets SIGKILL (`wait`); when either comes
/// before the start, nothing runs (`Error::TimedOut`, `Error::Cancelled`).
pub(crate) fn run_logged(
    mut command: Command,
    mut sink: File,
    cap: u64,
    deadline: Instant,
    cancel: &AtomicBool,
    mut on_output: impl FnMut(&[u8]) + Send + 'static,
) -> Result<Logged, Error> {
    let start = Instant::now();
    let (mut reader, writer) = std::io::pipe().map_err(Error::Spawn)?;
    command
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(writer.try_clone().map_err(Error::Spawn)?)
        .stderr(writer);
    if cancel.load(Ordering::SeqCst) {
        return Err(Error::Cancelled);
    }
    if Instant::now() >= deadline {
        return Err(Error::TimedOut);
    }
    let mut child = command.spawn().map_err(Error::Spawn)?;
    // The command keeps the ends of the pipe it gave to the child: the reader would never end.
    drop(command);
    let group = child.id() as i32;
    crate::agent_session::remember_group(group);
    let (done, ended) = std::sync::mpsc::channel();
    let truncated = Arc::new(AtomicBool::new(false));
    let cut = Arc::clone(&truncated);
    let failure = Arc::new(Mutex::new(None));
    let failed = Arc::clone(&failure);
    std::thread::spawn(move || {
        // Only the first failure: what comes after it follows from it.
        let fail = |err: std::io::Error| {
            let mut failure = failed.lock().unwrap_or_else(PoisonError::into_inner);
            failure.get_or_insert(err.to_string());
        };
        let mut left = cap;
        let mut broken = false;
        let mut buffer = [0; 8192];
        loop {
            let read = match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(err) => {
                    fail(err);
                    break;
                }
            };
            let kept = usize::try_from(left).unwrap_or(usize::MAX).min(read);
            left -= kept as u64;
            if !broken && let Err(err) = sink.write_all(&buffer[..kept]) {
                fail(err);
                // Read on, so that the child still ends; it is a failure, not a cut.
                broken = true;
            }
            if kept < read && !broken {
                cut.store(true, Ordering::SeqCst);
            }
            on_output(&buffer[..read]);
        }
        let _ = done.send(());
    });
    let waited = wait(
        &mut child,
        deadline,
        Duration::from_millis(20),
        Some(cancel),
    );
    let elapsed = start.elapsed();
    if ended.recv_timeout(LEFTOVER_LIMIT).is_err() {
        kill_group(&mut child);
        // One that left the group too is never waited for: its output goes on being discarded.
        let _ = ended.recv_timeout(LEFTOVER_LIMIT);
    }
    crate::agent_session::forget_group(group);
    let failure = failure
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    Ok(Logged {
        waited,
        failure,
        truncated: truncated.load(Ordering::SeqCst),
        elapsed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(20);

    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    /// `run_logged` on a file of its own: how it ended, the log and what `on_output` got.
    fn logged(
        command: Command,
        cap: u64,
        limit: Duration,
        cancel: &AtomicBool,
    ) -> (Result<Logged, Error>, Vec<u8>, Vec<u8>) {
        let file = tempfile::NamedTempFile::new().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let copy = Arc::clone(&seen);
        let result = run_logged(
            command,
            file.reopen().unwrap(),
            cap,
            Instant::now() + limit,
            cancel,
            move |bytes| copy.lock().unwrap().extend_from_slice(bytes),
        );
        let seen = seen.lock().unwrap().clone();
        (result, std::fs::read(file.path()).unwrap(), seen)
    }

    /// Whether the process `pid` is gone (a zombie of another parent still answers: a wait).
    fn gone(pid: &str) -> bool {
        let pid = nix::unistd::Pid::from_raw(pid.trim().parse().unwrap());
        let until = Instant::now() + Duration::from_secs(3);
        loop {
            if nix::sys::signal::kill(pid, None).is_err() {
                return true;
            }
            if Instant::now() > until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn the_log_has_the_stdout_and_the_stderr_in_order() {
        let script = "echo um; echo dois >&2; echo tres; cat; echo quatro >&2; exit 3";
        let (result, log, seen) = logged(sh(script), 1 << 20, LONG, &AtomicBool::new(false));
        let result = result.unwrap();
        assert!(matches!(result.waited, Waited::Exited(s) if s.code() == Some(3)));
        assert!(!result.truncated);
        assert_eq!(String::from_utf8_lossy(&log), "um\ndois\ntres\nquatro\n");
        assert_eq!(seen, log, "the caller sees the same bytes");
    }

    /// Past the cap the log stops, and the child, which writes far more than a pipe holds, still
    /// ends; the caller goes on seeing the output (the end of it is what matters).
    #[test]
    fn past_the_cap_the_log_stops_and_the_child_ends() {
        let script = "head -c 300000 /dev/zero | tr '\\0' a; echo fim";
        let (result, log, seen) = logged(sh(script), 1000, LONG, &AtomicBool::new(false));
        let result = result.unwrap();
        assert!(matches!(result.waited, Waited::Exited(s) if s.success()));
        assert!(result.truncated);
        assert_eq!(log.len(), 1000);
        assert_eq!(seen.len(), 300_004);
        assert!(seen.ends_with(b"fim\n"));
        // Exactly the cap is not a cut.
        let (result, log, _) = logged(sh("printf abc"), 3, LONG, &AtomicBool::new(false));
        assert!(!result.unwrap().truncated);
        assert_eq!(log, b"abc");
    }

    /// A log that can't be written is a failure, never a cut, and the child still ends.
    #[test]
    fn a_log_that_fails_is_told() {
        let full = File::options().write(true).open("/dev/full").unwrap();
        let logged = run_logged(
            sh("echo um; echo dois"),
            full,
            1 << 20,
            Instant::now() + LONG,
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        assert!(matches!(logged.waited, Waited::Exited(s) if s.success()));
        assert!(!logged.truncated && logged.failure.is_some());
    }

    /// Past the deadline the whole group dies, a grandchild included.
    #[test]
    fn past_the_deadline_the_whole_group_is_killed() {
        let script = "sleep 60 & echo $!; wait";
        let limit = Duration::from_millis(300);
        let start = Instant::now();
        let (result, log, _) = logged(sh(script), 1 << 20, limit, &AtomicBool::new(false));
        let result = result.unwrap();
        assert_eq!(result.waited, Waited::TimedOut);
        assert!(result.elapsed >= limit && start.elapsed() < Duration::from_secs(10));
        assert!(gone(&String::from_utf8(log).unwrap()));
    }

    #[test]
    fn a_cancel_kills_the_whole_group() {
        let cancel = Arc::new(AtomicBool::new(false));
        let setter = Arc::clone(&cancel);
        let thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            setter.store(true, Ordering::SeqCst);
        });
        let (result, log, _) = logged(sh("sleep 60 & echo $!; wait"), 1 << 20, LONG, &cancel);
        thread.join().unwrap();
        assert_eq!(result.unwrap().waited, Waited::Cancelled);
        assert!(gone(&String::from_utf8(log).unwrap()));
    }

    /// A process left behind with the output open does not hold the suite.
    #[test]
    fn a_leftover_that_holds_the_output_is_killed() {
        let start = Instant::now();
        let script = "sleep 60 & echo $!; exit 0";
        let (result, log, _) = logged(sh(script), 1 << 20, LONG, &AtomicBool::new(false));
        assert!(matches!(result.unwrap().waited, Waited::Exited(s) if s.success()));
        assert!(start.elapsed() < Duration::from_secs(10));
        assert!(gone(&String::from_utf8(log).unwrap()));
    }

    #[test]
    fn a_program_that_does_not_exist_is_the_error_of_the_spawn() {
        let command = Command::new("/nao-existe/programa");
        let (result, log, _) = logged(command, 1 << 20, LONG, &AtomicBool::new(false));
        assert!(matches!(result, Err(Error::Spawn(_))));
        assert!(log.is_empty());
    }
}

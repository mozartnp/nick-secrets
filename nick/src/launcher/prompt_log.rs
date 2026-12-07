//! The log of the prompt of `launcher::render` (NS-35, NS-52): the only writes of the launcher,
//! here so that the file of the launcher, which gets the project in every function, writes nothing
//! (the structural rule "only docs.rs writes in a project", tests/agent.rs). This file gets the dir
//! of the logs (the state dir of the nick, `paths::prompt_logs_dir`), never a project.

use std::path::{Path, PathBuf};

/// Writes `prompt` into `<logs_dir>/<kind>_<AAAAMMDD_HHMMSS>.md` (the instant `now`, in seconds
/// since the epoch, in the local time: `stamp`), creating the dir when missing (`mkdir -p`).
/// Returns the path of the log, or the message of what failed (no line break).
pub(super) fn write(
    logs_dir: &Path,
    kind: &str,
    now: i64,
    prompt: &[u8],
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(logs_dir).map_err(|err| {
        format!(
            "Erro: não consegui criar a pasta dos logs do prompt {}: {err}.",
            logs_dir.display()
        )
    })?;
    let log = logs_dir.join(format!("{kind}_{}.md", stamp(now)));
    std::fs::write(&log, prompt).map_err(|err| {
        format!(
            "Erro: não consegui gravar o log do prompt {}: {err}.",
            log.display()
        )
    })?;
    Ok(log)
}

/// `AAAAMMDD_HHMMSS` of the instant `secs` (seconds since the epoch) in the local time of the
/// process (its TZ), as `date +%Y%m%d_%H%M%S` named the logs. Without crate: `localtime_r` of the
/// libc the nix crate already exports (an instant it can't convert gives the UTC one).
pub(super) fn stamp(secs: i64) -> String {
    // SAFETY: `tm` is plain data that `localtime_r` fills; both pointers are valid for the call,
    // and `localtime_r` is the reentrant one (no static buffer shared with other threads).
    let tm = unsafe {
        let mut tm: nix::libc::tm = std::mem::zeroed();
        let time: nix::libc::time_t = secs;
        if nix::libc::localtime_r(&time, &mut tm).is_null() {
            nix::libc::gmtime_r(&time, &mut tm);
        }
        tm
    };
    format!(
        "{:04}{:02}{:02}_{:02}{:02}{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec
    )
}

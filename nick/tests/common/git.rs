//! git in the temporary dirs of the cases (NS-104): without the global and the system config of
//! the machine (a `core.excludesFile` or a hook of the machine would pass or fail a case for
//! nothing), with no repository looked for above the temporary dir of the system, a fixed author
//! and `main` as the first branch. The mold is the `docs::test_support::git` of the unit tests.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The temporary dir of the system, above the dir of every case.
pub fn ceiling() -> PathBuf {
    fs::canonicalize(std::env::temp_dir()).unwrap()
}

/// The environment of an isolated git: no config of the machine, no repository from the
/// temporary dir of the system up, and a `status` that never refreshes the index itself.
pub fn isolated() -> Vec<(OsString, OsString)> {
    [
        ("GIT_CONFIG_GLOBAL", OsString::from("/dev/null")),
        ("GIT_CONFIG_NOSYSTEM", "1".into()),
        ("GIT_CEILING_DIRECTORIES", ceiling().into_os_string()),
        ("GIT_OPTIONAL_LOCKS", "0".into()),
    ]
    .into_iter()
    .map(|(k, v)| (OsString::from(k), v))
    .collect()
}

/// git `args` in `dir`, isolated (`isolated`), with the author fixed.
pub fn git_out(dir: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .args(["-c", "init.defaultBranch=main"])
        .args(args)
        .current_dir(dir)
        .envs(isolated())
        .env("GIT_AUTHOR_NAME", "Teste")
        .env("GIT_AUTHOR_EMAIL", "teste@example.com")
        .env("GIT_COMMITTER_NAME", "Teste")
        .env("GIT_COMMITTER_EMAIL", "teste@example.com")
        .output()
        .unwrap()
}

/// `git_out` that must succeed: its stdout.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let out = git_out(dir, args);
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

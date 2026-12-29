//! NS-105: the shallow temporary repository of a run of the repetition (plan 3.3). Every run gets
//! a fresh repository in `<estado>/repeticao/tmp/` (never in the project): `git init`, a shallow
//! `fetch` from `file://` of the toplevel of the project (it only reads from it), the `STATE`
//! checked out and, when the `BASE` differs, `reset --mixed` to it, so the tree has the code of
//! the `STATE` as uncommitted changes over the `BASE`, as the Review saw it. Then the folders of
//! the nick that would give the answer away (`.nick/docs/` with the `review.md` and the defects
//! of the NS-104) are removed, the current `nick.conf` of the project is written and, in the
//! Review, the plan of the case.
//!
//! The rules of git of the NS-104 (D11/D12): never `push`, `pull`, `clone`, `remote` nor `gc`;
//! the single `fetch` is from `file://` of the project; no hook, no automatic gc nor maintenance,
//! no signature, no prompt; stdin null; `LC_ALL=C`; the variables that would point git elsewhere
//! are not inherited (a structural rule in tests/agent.rs, `repetition_git_violations`).

use crate::exec;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The git of the repetition: its program, environment on top of the one of the nick (the tests
/// give an isolated config) and the time limit of each command.
#[derive(Debug, Clone)]
pub struct Git {
    pub program: OsString,
    pub env: Vec<(OsString, OsString)>,
    pub limit: Duration,
}

impl Default for Git {
    /// `git`, with 2 minutes a command (a shallow fetch of a large project takes some seconds).
    fn default() -> Git {
        Git {
            program: "git".into(),
            env: Vec::new(),
            limit: Duration::from_secs(120),
        }
    }
}

/// The config of git on top of the one of the user (D12 of the NS-104), with no signature.
const GIT_CONFIG: [&str; 6] = [
    "core.hooksPath=/dev/null",
    "gc.auto=0",
    "maintenance.auto=false",
    "core.fsmonitor=false",
    "commit.gpgSign=false",
    "core.quotePath=false",
];

/// The folders of the `.nick/` of the state removed before the agent: the docs (the `review.md`
/// and the `defeitos-rodada-*.md` of the NS-104 give the answer), the cases, the variants, the
/// exchange folder and the usage of the operator.
pub const REMOVED: [&str; 5] = [
    ".nick/docs",
    ".nick/repeticao",
    ".nick/variants",
    ".nick/troca",
    ".nick/uso",
];

/// The prefix of the refs of the NS-104, whose parent is the default `BASE`.
pub const REVIEW_REFS: &str = "refs/nick/review/";

/// The state of a case resolved in the project: its toplevel and the two commits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub toplevel: PathBuf,
    pub state: String,
    pub base: String,
}

/// git with `args` in `dir`: its stdout, or the message of what failed.
fn run(git: &Git, dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let mut command = std::process::Command::new(&git.program);
    command.arg("-C").arg(dir);
    for config in GIT_CONFIG {
        command.args(["-c", config]);
    }
    command.args(args);
    for name in crate::snapshot::GIT_ENV_REMOVED {
        command.env_remove(name);
    }
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C")
        .envs(git.env.iter().map(|(k, v)| (k, v)));
    match exec::run_captured(command, None, Instant::now() + git.limit) {
        Ok(out) if out.code == Some(0) => Ok(out.stdout),
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stderr);
            let line = text
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty() && !l.starts_with("hint:"))
                .unwrap_or("");
            let line = line
                .strip_prefix("fatal: ")
                .or_else(|| line.strip_prefix("error: "))
                .unwrap_or(line);
            Err(if line.is_empty() {
                format!("git {} saiu com {:?}", args[0], out.code)
            } else {
                format!("git {}: {line}", args[0])
            })
        }
        Err(exec::Error::Spawn(e)) => Err(format!("git não pôde ser executado: {e}")),
        Err(exec::Error::TimedOut | exec::Error::Cancelled) => {
            Err(format!("git {}: prazo esgotado", args[0]))
        }
    }
}

fn line(bytes: Vec<u8>) -> String {
    String::from_utf8_lossy(&bytes).trim_end().to_string()
}

/// The sha of the commit `rev` of `toplevel`, or `None` when it names no commit.
fn commit(git: &Git, toplevel: &Path, rev: &str) -> Result<Option<String>, String> {
    let spec = format!("{rev}^{{commit}}");
    match run(
        git,
        toplevel,
        &["rev-parse", "-q", "--verify", "--end-of-options", &spec],
    ) {
        Ok(out) => Ok(Some(line(out))),
        Err(e) if e.starts_with("git rev-parse") => Ok(None),
        Err(e) => Err(e),
    }
}

/// `state` and `base` of a case resolved to shas in the repository of `project` (`BASE` empty:
/// the parent of a `refs/nick/review/*`, the `STATE` itself otherwise).
pub fn resolve(git: &Git, project: &Path, state: &str, base: &str) -> Result<Resolved, String> {
    let toplevel = run(git, project, &["rev-parse", "--show-toplevel"])
        .map_err(|_| format!("{} não é um repositório git.", project.display()))?;
    let toplevel = PathBuf::from(line(toplevel));
    let what = |rev: &str| {
        if rev.starts_with("refs/") {
            format!("A ref {rev} não existe no projeto.")
        } else {
            format!("O commit {rev} não existe no projeto.")
        }
    };
    let state_sha = commit(git, &toplevel, state)?.ok_or_else(|| what(state))?;
    let base_sha = if !base.is_empty() {
        commit(git, &toplevel, base)?.ok_or_else(|| what(base))?
    } else if state.starts_with(REVIEW_REFS) {
        commit(git, &toplevel, &format!("{state_sha}^1"))?.ok_or_else(|| {
            format!(
                "O estado {state} não tem pai (um repositório sem commit quando foi guardado): \
                 informe o BASE."
            )
        })?
    } else {
        state_sha.clone()
    };
    Ok(Resolved {
        toplevel,
        state: state_sha,
        base: base_sha,
    })
}

/// The temporary repository of a run: removed on drop (the end of the run, an error in the middle
/// or Ctrl+C), after its output is copied.
#[derive(Debug)]
pub struct TempRepo {
    dir: tempfile::TempDir,
    pub repo: PathBuf,
}

impl TempRepo {
    /// The folder that holds the repository (removed on drop).
    pub fn path(&self) -> &Path {
        self.dir.path()
    }
}

/// What the agent finds written in the repository besides the state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Extra {
    /// The `nick.conf` of the project now (the jail, the stack and the flags of today).
    pub nick_conf: Vec<u8>,
    /// Review: the ID and the plan of the case, at `.nick/docs/<ID>/plan.md`.
    pub plan: Option<(String, Vec<u8>)>,
}

/// A path of the repository that must not be a link (a link in the state would take a write out
/// of the temporary dir): a link or a file in its place is removed.
fn no_link(path: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() || m.is_file() => std::fs::remove_file(path)
            .map_err(|e| format!("Não consegui remover {}: {e}.", path.display())),
        _ => Ok(()),
    }
}

/// The temporary repository of a run of `resolved` in a new folder of `root` (created when
/// missing), ready for the agent (see the module).
pub fn prepare(
    git: &Git,
    root: &Path,
    resolved: &Resolved,
    extra: &Extra,
) -> Result<TempRepo, String> {
    std::fs::create_dir_all(root)
        .map_err(|e| format!("Não consegui criar {}: {e}.", root.display()))?;
    let dir = tempfile::Builder::new()
        .prefix("run-")
        .tempdir_in(root)
        .map_err(|e| {
            format!(
                "Não consegui criar a pasta temporária em {}: {e}.",
                root.display()
            )
        })?;
    let repo = dir.path().join("repo");
    let init = dir.path();
    run(git, init, &["init", "-q", "repo"])?;
    let url = format!("file://{}", resolved.toplevel.display());
    let mut fetch = vec![
        "fetch",
        "-q",
        "--no-tags",
        "--depth=1",
        url.as_str(),
        &resolved.state,
    ];
    if resolved.base != resolved.state {
        fetch.push(&resolved.base);
    }
    run(git, &repo, &fetch)?;
    run(git, &repo, &["checkout", "-q", "--detach", &resolved.state])?;
    if resolved.base != resolved.state {
        run(git, &repo, &["reset", "-q", "--mixed", &resolved.base])?;
    }
    // `.nick` first: a link in its place would take the paths below (and their removal) out of
    // the temporary repository.
    let nick = repo.join(".nick");
    no_link(&nick)?;
    for removed in REMOVED {
        let path = repo.join(removed);
        no_link(&path)?;
        if path.is_dir() {
            std::fs::remove_dir_all(&path)
                .map_err(|e| format!("Não consegui remover {}: {e}.", path.display()))?;
        }
    }
    std::fs::create_dir_all(&nick)
        .map_err(|e| format!("Não consegui criar {}: {e}.", nick.display()))?;
    let conf = nick.join("nick.conf");
    no_link(&conf)?;
    std::fs::write(&conf, &extra.nick_conf)
        .map_err(|e| format!("Não consegui gravar {}: {e}.", conf.display()))?;
    if let Some((id, plan)) = &extra.plan {
        let file = repo.join(crate::docs::plan_path(id));
        let parent = file.parent().unwrap_or(&repo);
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Não consegui criar {}: {e}.", parent.display()))?;
        std::fs::write(&file, plan)
            .map_err(|e| format!("Não consegui gravar {}: {e}.", file.display()))?;
    }
    Ok(TempRepo { dir, repo })
}

/// What the agent changed in `repo` against `base`, the untracked files included (`add -N`
/// first): for the NS-106 to see if it touched the code.
pub fn diff(git: &Git, repo: &Path, base: &str) -> Result<Vec<u8>, String> {
    run(git, repo, &["add", "-N", "--", "."])?;
    run(
        git,
        repo,
        &[
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--end-of-options",
            base,
        ],
    )
}

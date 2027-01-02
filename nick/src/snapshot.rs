//! The reviewed code saved when the Review rejects (docs/regras/snapshot.md;
//! .nick/HISTORY.md, NS-104).

use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::time::Duration;

/// The last round of a `review.md` (`docs::ReviewRound`), rejected: its number (from 1), its
/// `gravada_em` and the gravities its block declared (alta, média, baixa).
#[derive(Debug, Clone, Copy)]
pub struct Round<'a> {
    pub number: usize,
    pub at: &'a str,
    pub declared: [i64; 3],
}

/// What a capture did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The ref `reference` was created; `skipped` are the files left out for looking like a
    /// secret, `mirrors` the remotes configured as mirrors (a push to them takes the ref).
    Saved {
        reference: String,
        skipped: Vec<String>,
        mirrors: Vec<String>,
    },
    /// The ref of the round already exists (D3).
    AlreadySaved,
    /// The project is not in a git repository.
    NotGit,
    /// The first useful line of the stderr of git, or `TIME_LIMIT_MESSAGE`.
    Failed(String),
}

/// The failure of a command past its time limit.
pub const TIME_LIMIT_MESSAGE: &str = "prazo esgotado";

/// The git the capture runs: its program and environment on top of the one of the nick, and the
/// time limits (plan 3.2: 5 s for each command, 15 s for the whole capture). The tests give an
/// isolated config, a PATH without git or a program that sleeps.
#[derive(Debug, Clone)]
pub struct Git {
    pub program: OsString,
    pub env: Vec<(OsString, OsString)>,
    pub command_limit: Duration,
    pub total_limit: Duration,
}

impl Default for Git {
    fn default() -> Git {
        Git {
            program: "git".into(),
            env: Vec::new(),
            command_limit: Duration::from_secs(5),
            total_limit: Duration::from_secs(15),
        }
    }
}

impl Git {
    /// This git for a suite of `project`: looked for, with what it runs, in `path` (the PATH of the
    /// nick) without anything of the project (`paths::path_outside`, NS-109).
    pub fn outside(mut self, path: Option<&OsStr>, project: &Path) -> Git {
        if let Some(path) = path {
            let path = crate::paths::path_outside(path, project);
            self.env.push(("PATH".into(), path));
        }
        self
    }
}

/// `refs/nick/review/<key>/<round>`: where the code of a rejected round is saved.
pub fn reference(key: &str, round: usize) -> String {
    format!("refs/nick/review/{key}/{round}")
}

/// Saves the code of `project` for the rejected `round` of the ticket `key` (NS-104), with
/// `review`, the bytes of its `review.md` already read (a rewrite of the Review meanwhile does
/// not race the capture). `Git::default()`: the git of the PATH, with the config of the user.
pub fn capture(project: &Path, key: &str, round: Round, review: &[u8]) -> Outcome {
    capture_with(&Git::default(), project, key, round, review)
}

/// `capture` with the git `git` (plan 3.2). Every command runs on a temporary index, out of the
/// project: the tree, the index, the branches, the tags and the stash of the project never
/// change; git writes only objects and the new ref under `refs/nick/`.
pub fn capture_with(git: &Git, project: &Path, key: &str, round: Round, review: &[u8]) -> Outcome {
    if !crate::tickets::jira_id_valid(key) || round.number == 0 {
        return Outcome::Failed(format!("ID inválido para uma ref: {key}"));
    }
    let index = match tempfile::TempDir::new() {
        Ok(dir) => dir,
        Err(err) => return Outcome::Failed(err.to_string()),
    };
    let mut runner = Runner::new(git, Some(index.path().join("index")));
    match runner.capture(project, key, round, review) {
        Ok(outcome) => outcome,
        Err(Failure::NotGit) => Outcome::NotGit,
        Err(Failure::Message(message)) => Outcome::Failed(message),
    }
}

/// The version of the code of a project (NS-96): what a suite ran on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeVersion {
    /// The commit of `HEAD`; `None` without a commit.
    pub head: Option<String>,
    /// The branch; `None` with `HEAD` detached.
    pub branch: Option<String>,
    /// The tree of the code as it is in the project: two versions with the same one are the same
    /// code, committed or not.
    pub tree: String,
    /// Whether the code has changes out of the commit.
    pub dirty: bool,
}

/// Why there is no version of the code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VersionError {
    /// The project is not in a git repository.
    NotGit,
    /// git failed (its error) or passed its time limit.
    Failed(String),
}

/// The version of the code of `project` now, by the steps of the capture on a temporary index
/// (`Runner::stage_working_tree`): the tracked files as they are and the untracked ones that git
/// does not ignore. What looks like a secret stays out (a limitation), and so does the `.nick/`
/// of the project, tracked or not: the logs of the suite, the `review.md` and the prints change
/// during the work and are not code. Nothing is written in the project: git puts the objects in
/// a temporary folder, and no ref is created.
pub fn code_version(git: &Git, project: &Path) -> Result<CodeVersion, VersionError> {
    let temporary =
        || tempfile::TempDir::new().map_err(|err| VersionError::Failed(err.to_string()));
    let (index, objects) = (temporary()?, temporary()?);
    let mut runner = Runner::new(git, Some(index.path().join("index")));
    runner
        .code_version(project, objects.path())
        .map_err(|failure| match failure {
            Failure::NotGit => VersionError::NotGit,
            Failure::Message(message) => VersionError::Failed(message),
        })
}

/// The capture of the last of `rounds` (the rounds of the `review.md` of `key`, NS-103), shared
/// by the collection and the opening of a Development (D8): nothing (`None`) when there are no
/// rounds, when the last is approved, or when the last Development of the ticket
/// (`last_development`, its `opened_at`) opened after it (D7). Otherwise the round and what the
/// capture of the whole `review.md` (`docs::read_review_file`) gave, `AlreadySaved` included.
pub fn capture_last(
    project: &Path,
    key: &str,
    rounds: &[crate::docs::ReviewRound],
    last_development: Option<&str>,
) -> Option<(usize, Outcome)> {
    let last = rounds.last().filter(|round| !round.approved)?;
    if last_development.is_some_and(|opened| opened_after(opened, &last.at)) {
        return None;
    }
    let round = Round {
        number: rounds.len(),
        at: &last.at,
        declared: last.severity,
    };
    let outcome = match crate::docs::read_review_file(project, key) {
        Ok(review) => capture(project, key, round, &review),
        Err(err) => Outcome::Failed(format!(
            "leitura do {}: {err}",
            crate::docs::REVIEW_FILE_NAME
        )),
    };
    Some((round.number, outcome))
}

/// Step 10 of the capture: creates `reference` at `commit` only if it does not exist. `Ok(false)`
/// when it already existed (another capture made it first).
pub fn create_reference(
    git: &Git,
    project: &Path,
    reference: &str,
    commit: &str,
) -> Result<bool, String> {
    let mut runner = Runner::new(git, None);
    let top = runner.toplevel(project).map_err(Failure::text)?;
    runner
        .create_reference(&top, reference, commit)
        .map_err(Failure::text)
}

/// Whether the round `round` of `key` was saved in `project`: `None` when it is not a git
/// repository or git fails.
pub fn saved(project: &Path, key: &str, round: usize) -> Option<bool> {
    saved_with(&Git::default(), project, key, round)
}

/// `saved` with the git `git`.
pub fn saved_with(git: &Git, project: &Path, key: &str, round: usize) -> Option<bool> {
    if !crate::tickets::jira_id_valid(key) {
        return None;
    }
    let mut runner = Runner::new(git, None);
    let top = runner.toplevel(project).ok()?;
    runner.exists(&top, &reference(key, round)).ok()
}

/// What git does with a path of a project (`check_ignore`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ignore {
    /// The project is not in a repository.
    NotGit,
    NotIgnored,
    /// Ignored, by the rule git gives (`<source>:<line>:<pattern>`).
    Ignored(String),
    /// git failed (its error) or passed its time limit.
    Failed(String),
}

/// Whether git ignores `path` (relative to `project`), by every source of rules (the
/// `.gitignore` files, `.git/info/exclude`, `core.excludesFile`): `git check-ignore -v`, read
/// only, through the same runner as the capture (its limits and environment). Added by the review
/// of the NS-92 (round 2) for the check of the history; nothing of the capture changed. A tracked
/// path is not ignored (it is versioned). With `-v` git exits 0 also when the last rule that
/// matches is a `!` one: that is not ignored either.
pub fn check_ignore(git: &Git, project: &Path, path: &str) -> Ignore {
    let mut runner = Runner::new(git, None);
    let run = match runner.run(project, &["check-ignore", "-v", "--", path], None) {
        Ok(run) => run,
        Err(failure) => return Ignore::Failed(failure.text()),
    };
    match run.code {
        Some(1) => Ignore::NotIgnored,
        Some(0) => {
            let stdout = String::from_utf8_lossy(&run.stdout);
            let rule = stdout.split('\t').next().unwrap_or_default().trim();
            if rule
                .splitn(3, ':')
                .nth(2)
                .is_some_and(|pattern| pattern.starts_with('!'))
            {
                Ignore::NotIgnored
            } else {
                Ignore::Ignored(rule.to_string())
            }
        }
        _ if run.not_git() => Ignore::NotGit,
        _ => Ignore::Failed(run.error()),
    }
}

/// What git gives of the paths of a project for the check of its references (NS-94).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Paths {
    /// The project is not in a repository.
    NotGit,
    /// The paths, relative to the project.
    Found(Vec<String>),
    /// git failed (its error) or passed its time limit.
    Failed(String),
}

/// The files of `project` that git does not ignore, the tracked and the untracked ones, relative
/// to it: `git ls-files -z --cached --others --exclude-standard`, read only, through the same
/// runner as the capture. Added by the manual test of the NS-94, so that a short name is never
/// found in an ignored folder; nothing of the capture changed.
pub fn project_files(git: &Git, project: &Path) -> Paths {
    let args = [
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
    ];
    paths_of(git, project, &args, None, &[0])
}

/// Which of `paths` (relative to `project`) git ignores, by every source of rules, whether they
/// exist or not: `git check-ignore -z --stdin`, read only. Without `-v`, a path whose last rule
/// is a `!` one, or a tracked one, is not given back; git exits 1 when none is ignored.
pub fn ignored_paths(git: &Git, project: &Path, paths: &[String]) -> Paths {
    let mut input = Vec::new();
    for path in paths {
        input.extend_from_slice(path.as_bytes());
        input.push(0);
    }
    let args = ["check-ignore", "-z", "--stdin"];
    paths_of(git, project, &args, Some(input), &[0, 1])
}

/// The `-z` list of paths of git with `args` in `project`, when it exits with one of `codes`.
fn paths_of(
    git: &Git,
    project: &Path,
    args: &[&str],
    input: Option<Vec<u8>>,
    codes: &[i32],
) -> Paths {
    let mut runner = Runner::new(git, None);
    match runner.run(project, args, input) {
        Err(failure) => Paths::Failed(failure.text()),
        Ok(run) if run.code.is_some_and(|code| codes.contains(&code)) => {
            Paths::Found(Runner::paths(&run))
        }
        Ok(run) if run.not_git() => Paths::NotGit,
        Ok(run) => Paths::Failed(run.error()),
    }
}

/// Whether a Development agent opened at `opened_at` may have changed the code reviewed in the
/// round written at `round_at` (D7): when it opened after it. Both are RFC 3339 in UTC, maybe with
/// different fractions (`usage::utc_timestamp`), so compared as instants, never as text. One that
/// is not a valid instant counts as after: the capture is skipped rather than saving a state that
/// may be wrong.
pub fn opened_after(opened_at: &str, round_at: &str) -> bool {
    match (instant(opened_at), instant(round_at)) {
        (Some(opened), Some(round)) => opened > round,
        _ => true,
    }
}

/// An RFC 3339 instant in UTC (`usage::utc_timestamp`) as a key that orders by time: the date and
/// the time (fixed width) and the fraction in nanoseconds.
pub(crate) fn instant(at: &str) -> Option<(&str, u64)> {
    let utc = crate::usage::utc_timestamp(at)?.strip_suffix('Z')?;
    let (base, fraction) = utc.split_once('.').unwrap_or((utc, ""));
    let nanos: String = fraction
        .chars()
        .chain(std::iter::repeat('0'))
        .take(9)
        .collect();
    Some((base, nanos.parse().ok()?))
}

/// Now, in UTC, as `2026-12-22T10:00:00Z` (the `capturado_em` of the message).
fn utc_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    utc_text(secs)
}

/// `secs` since the epoch as `YYYY-MM-DDTHH:MM:SSZ` (`usage::utc_text`).
fn utc_text(secs: u64) -> String {
    crate::usage::utc_text(i64::try_from(secs).unwrap_or(i64::MAX))
}

/// Why a capture stopped.
enum Failure {
    NotGit,
    Message(String),
}

impl Failure {
    fn text(self) -> String {
        match self {
            Failure::NotGit => "não é um repositório git".into(),
            Failure::Message(message) => message,
        }
    }
}

/// What a command of git gave back.
struct Run {
    code: Option<i32>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

impl Run {
    fn ok(&self) -> bool {
        self.code == Some(0)
    }

    /// Whether git failed because the folder is not in a repository.
    fn not_git(&self) -> bool {
        String::from_utf8_lossy(&self.stderr).contains("not a git repository")
    }

    /// The stdout as one line of text (a path, a sha).
    fn line(&self) -> String {
        String::from_utf8_lossy(&self.stdout)
            .trim_end_matches('\n')
            .to_string()
    }

    /// The first line of the stderr that says something, without the `fatal: `/`error: ` of git.
    fn error(&self) -> String {
        let text = String::from_utf8_lossy(&self.stderr);
        let line = text
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with("hint:"))
            .unwrap_or("");
        let line = ["fatal: ", "error: "]
            .into_iter()
            .find_map(|prefix| line.strip_prefix(prefix))
            .unwrap_or(line);
        if line.is_empty() {
            format!(
                "git saiu com {}",
                self.code.map_or("sinal".into(), |c| c.to_string())
            )
        } else {
            line.to_string()
        }
    }
}

/// The config of git on top of the one of the user (D12): no hook, no automatic gc nor
/// maintenance, no fsmonitor; the signature of the commit is never asked (no pinentry).
const GIT_CONFIG: [&str; 4] = [
    "core.hooksPath=/dev/null",
    "gc.auto=0",
    "maintenance.auto=false",
    "core.fsmonitor=false",
];

/// The variables of the environment of the nick that would point git elsewhere (another
/// repository, index or set of pathspecs): never inherited.
pub(crate) const GIT_ENV_REMOVED: [&str; 9] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_NAMESPACE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_GLOB_PATHSPECS",
    "GIT_NOGLOB_PATHSPECS",
    "GIT_ICASE_PATHSPECS",
];

/// The author and the committer of the saved commit (D13): fixed, so it works without a
/// `user.name` and never passes for the operator.
const IDENTITY: [(&str, &str); 4] = [
    ("GIT_AUTHOR_NAME", "nick"),
    ("GIT_AUTHOR_EMAIL", "nick@localhost"),
    ("GIT_COMMITTER_NAME", "nick"),
    ("GIT_COMMITTER_EMAIL", "nick@localhost"),
];

/// The working tree on the temporary index (`Runner::stage_working_tree`).
struct WorkingTree {
    /// The commit of `HEAD`; `None` without a commit.
    head: Option<String>,
    /// The changed files left out, sorted.
    skipped: Vec<String>,
    /// Whether a changed file went in.
    changed: bool,
}

/// Runs the commands of one capture, with the time limits of `git`.
struct Runner<'a> {
    git: &'a Git,
    index: Option<std::path::PathBuf>,
    /// Where git writes its objects, and the objects of the project it reads (NS-96); `None`
    /// writes them in the project, as the capture does.
    objects: Option<(std::path::PathBuf, std::path::PathBuf)>,
    deadline: std::time::Instant,
}

impl<'a> Runner<'a> {
    fn new(git: &'a Git, index: Option<std::path::PathBuf>) -> Runner<'a> {
        Runner {
            git,
            index,
            objects: None,
            deadline: std::time::Instant::now() + git.total_limit,
        }
    }

    /// git with `args` in `dir`, `input` written to its stdin (null without it). Its stdout and
    /// stderr are drained by threads while it runs (a list of files may be larger than a pipe,
    /// plan 3.2: so not `launcher::run_with_time_limit`, which reads after the exit). It runs in a
    /// process group of its own; past the limit of the command (or of the capture) the whole
    /// group gets SIGKILL, and the failure is `TIME_LIMIT_MESSAGE`.
    fn run(&mut self, dir: &Path, args: &[&str], input: Option<Vec<u8>>) -> Result<Run, Failure> {
        let now = std::time::Instant::now();
        let deadline = self.deadline.min(now + self.git.command_limit);
        let mut command = std::process::Command::new(&self.git.program);
        command.arg("-C").arg(dir);
        for config in GIT_CONFIG {
            command.args(["-c", config]);
        }
        command.args(args);
        for name in GIT_ENV_REMOVED {
            command.env_remove(name);
        }
        command
            .envs(IDENTITY)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .envs(self.git.env.iter().map(|(k, v)| (k, v)));
        if let Some(index) = &self.index {
            command.env("GIT_INDEX_FILE", index);
        }
        if let Some((written, read)) = &self.objects {
            command
                .env("GIT_OBJECT_DIRECTORY", written)
                .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", read);
        }
        // NS-105: the group, the threads that drain the pipes and the SIGKILL past the limit are
        // the executor of exec.rs, taken out of here without changing it.
        match crate::exec::run_captured(command, input, deadline) {
            Ok(out) => Ok(Run {
                code: out.code,
                stdout: out.stdout,
                stderr: out.stderr,
            }),
            Err(crate::exec::Error::Spawn(err)) => Err(Failure::Message(format!(
                "git não pôde ser executado: {err}"
            ))),
            Err(crate::exec::Error::TimedOut | crate::exec::Error::Cancelled) => {
                Err(Failure::Message(TIME_LIMIT_MESSAGE.into()))
            }
        }
    }

    /// `run`, failing with its error when it does not succeed.
    fn checked(
        &mut self,
        dir: &Path,
        args: &[&str],
        input: Option<Vec<u8>>,
    ) -> Result<Run, Failure> {
        let run = self.run(dir, args, input)?;
        if run.ok() {
            Ok(run)
        } else {
            Err(Failure::Message(run.error()))
        }
    }

    /// Step 1: the top of the repository of `project` (`NotGit` out of one).
    fn toplevel(&mut self, project: &Path) -> Result<std::path::PathBuf, Failure> {
        let run = self.run(project, &["rev-parse", "--show-toplevel"], None)?;
        if run.ok() {
            use std::os::unix::ffi::OsStringExt;
            let mut bytes = run.stdout;
            if bytes.last() == Some(&b'\n') {
                bytes.pop();
            }
            return Ok(OsString::from_vec(bytes).into());
        }
        if run.not_git() {
            Err(Failure::NotGit)
        } else {
            Err(Failure::Message(run.error()))
        }
    }

    /// Whether `name` (a ref, or `HEAD^{commit}`) resolves in the repository at `top`.
    fn exists(&mut self, top: &Path, name: &str) -> Result<bool, Failure> {
        let run = self.run(top, &["rev-parse", "-q", "--verify", name], None)?;
        match run.code {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(Failure::Message(run.error())),
        }
    }

    /// Step 10: `update-ref <reference> <commit> ""` (created only if missing). When it fails
    /// because the ref appeared meanwhile, `Ok(false)`.
    fn create_reference(
        &mut self,
        top: &Path,
        reference: &str,
        commit: &str,
    ) -> Result<bool, Failure> {
        let run = self.run(top, &["update-ref", reference, commit, ""], None)?;
        if run.ok() {
            Ok(true)
        } else if self.exists(top, reference)? {
            Ok(false)
        } else {
            Err(Failure::Message(run.error()))
        }
    }

    /// The paths of a `-z` list.
    fn paths(run: &Run) -> Vec<String> {
        run.stdout
            .split(|b| *b == 0)
            .filter(|p| !p.is_empty())
            .map(|p| String::from_utf8_lossy(p).into_owned())
            .collect()
    }

    /// The raw paths of a `-z` list (the names that are not UTF-8 go to `add` as they are).
    fn raw_paths(run: &Run) -> Vec<Vec<u8>> {
        run.stdout
            .split(|b| *b == 0)
            .filter(|p| !p.is_empty())
            .map(<[u8]>::to_vec)
            .collect()
    }

    /// Step 3 with the stat of the project (review of the NS-104, problem 5): the temporary
    /// index starts from a copy of the index of the project (read, never written) and
    /// `read-tree -m HEAD` makes it the tree of `HEAD`, keeping the stat of the entries equal to
    /// it, so the refresh reads only the files that changed (an index from `read-tree HEAD` has no
    /// stat, and the refresh would read every tracked file). `false` when it cannot start from
    /// there (no index, an index with a conflict, a split index): the caller reads `HEAD` alone,
    /// over whatever the copy left (`read-tree` without `-m` replaces the index).
    fn seed_index(&mut self, top: &Path) -> Result<bool, Failure> {
        let Some(temporary) = self.index.clone() else {
            return Ok(false);
        };
        let git_dir = self.checked(top, &["rev-parse", "--absolute-git-dir"], None)?;
        let project_index = Path::new(&git_dir.line()).join("index");
        if std::fs::copy(project_index, &temporary).is_err() {
            return Ok(false);
        }
        Ok(self.run(top, &["read-tree", "-m", "HEAD"], None)?.ok())
    }

    /// The temporary index with the working tree at `top`: `HEAD` and, over it, the tracked files
    /// changed and the untracked ones not ignored whose path (relative to `top`) `keep` accepts.
    fn stage_working_tree(
        &mut self,
        top: &Path,
        keep: impl Fn(&str) -> bool,
    ) -> Result<WorkingTree, Failure> {
        let head = if self.exists(top, "HEAD^{commit}")? {
            Some(
                self.checked(top, &["rev-parse", "HEAD^{commit}"], None)?
                    .line(),
            )
        } else {
            None
        };
        if head.is_none() {
            self.checked(top, &["read-tree", "--empty"], None)?;
        } else if !self.seed_index(top)? {
            self.checked(top, &["read-tree", "HEAD"], None)?;
        }
        // Its exit says whether something changed; what changed is the diff-files below.
        self.run(top, &["update-index", "-q", "--refresh"], None)?;
        let changed = self.checked(
            top,
            &["diff-files", "-z", "--name-only", "--no-renames"],
            None,
        )?;
        let untracked = self.checked(
            top,
            &["ls-files", "-z", "--others", "--exclude-standard"],
            None,
        )?;
        let mut skipped = Vec::new();
        let mut allowed = Vec::new();
        for (name, raw) in Self::paths(&changed)
            .into_iter()
            .zip(Self::raw_paths(&changed))
            .chain(
                Self::paths(&untracked)
                    .into_iter()
                    .zip(Self::raw_paths(&untracked)),
            )
        {
            if keep(&name) {
                allowed.push(raw);
            } else {
                skipped.push(name);
            }
        }
        skipped.sort();
        skipped.dedup();
        let staged = !allowed.is_empty();
        if staged {
            let list: Vec<u8> = allowed
                .into_iter()
                .flat_map(|mut p| {
                    p.push(0);
                    p
                })
                .collect();
            self.checked(
                top,
                &[
                    "--literal-pathspecs",
                    "add",
                    "-A",
                    "--pathspec-from-file=-",
                    "--pathspec-file-nul",
                ],
                Some(list),
            )?;
        }
        Ok(WorkingTree {
            head,
            skipped,
            changed: staged,
        })
    }

    /// The steps of `code_version`, with the objects written in the folder `written`.
    fn code_version(&mut self, project: &Path, written: &Path) -> Result<CodeVersion, Failure> {
        let top = self.toplevel(project)?;
        let prefix = self
            .checked(project, &["rev-parse", "--show-prefix"], None)?
            .line();
        let read = self
            .checked(&top, &["rev-parse", "--git-path", "objects"], None)?
            .line();
        self.objects = Some((written.to_path_buf(), top.join(read)));
        let nick_dir = format!("{prefix}{}/", crate::docs::NICK_DIR_NAME);
        let WorkingTree { head, changed, .. } = self.stage_working_tree(&top, |name| {
            !secret_like(name) && !name.starts_with(&nick_dir)
        })?;
        // The tracked ones, which came from `HEAD`.
        self.checked(
            &top,
            &[
                "--literal-pathspecs",
                "rm",
                "-r",
                "-q",
                "-f",
                "--cached",
                "--ignore-unmatch",
                "--",
                &nick_dir,
            ],
            None,
        )?;
        let tree = self.checked(&top, &["write-tree"], None)?.line();
        let branch = self.run(&top, &["symbolic-ref", "-q", "--short", "HEAD"], None)?;
        Ok(CodeVersion {
            head,
            branch: branch.ok().then(|| branch.line()),
            tree,
            dirty: changed,
        })
    }

    /// Steps 2 to 11 (plan 3.2).
    fn capture(
        &mut self,
        project: &Path,
        key: &str,
        round: Round,
        review: &[u8],
    ) -> Result<Outcome, Failure> {
        let top = self.toplevel(project)?;
        let prefix = self
            .checked(project, &["rev-parse", "--show-prefix"], None)?
            .line();
        let reference = reference(key, round.number);
        if self.exists(&top, &reference)? {
            return Ok(Outcome::AlreadySaved);
        }
        let WorkingTree { head, skipped, .. } =
            self.stage_working_tree(&top, |name| !secret_like(name))?;
        let docs = format!("{prefix}{}", crate::docs::dir_text(key));
        let defects = crate::docs::defects_document(
            key,
            round.number,
            round.declared,
            &crate::docs::review_defects(review),
        );
        for (name, bytes) in [
            (crate::docs::REVIEW_FILE_NAME.to_string(), review.to_vec()),
            (
                crate::docs::defects_file_name(round.number),
                defects.into_bytes(),
            ),
        ] {
            let sha = self
                .checked(&top, &["hash-object", "-w", "--stdin"], Some(bytes))?
                .line();
            let info = format!("100644,{sha},{docs}{name}");
            self.checked(&top, &["update-index", "--add", "--cacheinfo", &info], None)?;
        }
        let tree = self.checked(&top, &["write-tree"], None)?.line();
        let branch = self.run(&top, &["symbolic-ref", "-q", "--short", "HEAD"], None)?;
        let origin = format!(
            "{} {}",
            if branch.ok() {
                branch.line()
            } else {
                "HEAD destacado".into()
            },
            head.as_deref().unwrap_or("sem commit")
        );
        let message = commit_message(key, round, &utc_now(), &origin, &skipped);
        let mut args = vec!["commit-tree", "--no-gpg-sign", tree.as_str()];
        if let Some(head) = &head {
            args.extend(["-p", head.as_str()]);
        }
        let commit = self
            .checked(&top, &args, Some(message.into_bytes()))?
            .line();
        if !self.create_reference(&top, &reference, &commit)? {
            return Ok(Outcome::AlreadySaved);
        }
        let mirrors = self.mirrors(&top)?;
        Ok(Outcome::Saved {
            reference,
            skipped,
            mirrors,
        })
    }

    /// Step 11: the remotes with `remote.<name>.mirror` true (D11).
    fn mirrors(&mut self, top: &Path) -> Result<Vec<String>, Failure> {
        let run = self.run(
            top,
            &["config", "-z", "--get-regexp", r"^remote\..*\.mirror$"],
            None,
        )?;
        if !run.ok() {
            // 1: no such key.
            return if run.code == Some(1) {
                Ok(Vec::new())
            } else {
                Err(Failure::Message(run.error()))
            };
        }
        Ok(Self::paths(&run)
            .into_iter()
            .filter_map(|entry| {
                let (key, value) = entry.split_once('\n')?;
                let name = key.strip_prefix("remote.")?.strip_suffix(".mirror")?;
                matches!(
                    value.to_ascii_lowercase().as_str(),
                    "true" | "yes" | "on" | "1"
                )
                .then(|| name.to_string())
            })
            .collect())
    }
}

/// The message of the saved commit (plan 3.5).
fn commit_message(key: &str, round: Round, now: &str, origin: &str, skipped: &[String]) -> String {
    let mut message = format!(
        "nick: código revisado - {key}, rodada {n} reprovada\n\nticket: {key}\nrodada: {n}\n\
         gravada_em: {at}\ncapturado_em: {now}\norigem: {origin}\n",
        n = round.number,
        at = round.at,
    );
    if !skipped.is_empty() {
        message.push_str(&format!(
            "fora_por_parecer_segredo: {}\n",
            skipped.join(", ")
        ));
    }
    message
}

/// What looks like a secret (NS-104, D6, plan 3.3), compared in lowercase. The list is wide on
/// purpose: a false positive costs only a warning (the file stays out of the saved state, named
/// to the operator), a false negative leaks. Code files with "secret" in the name, like this
/// module's own `secret_like`, fall in the rule too (accepted, plan 7). The rules of the name are
/// of the file (the last component) only, and the one of the folders below of any folder
/// (decision of the analyst, 2026-12-22).
///
/// The files of environment: `.env` and `.env.*`, but the examples.
const ENV_NAME: &str = ".env";
const ENV_EXAMPLES: [&str; 3] = [".env.example", ".env.sample", ".env.template"];
/// Keys (PuTTY and Apple included), certificates, keystores, vaults, the variables and the state
/// of terraform, VPN, kubernetes.
const SECRET_EXTENSIONS: [&str; 18] = [
    ".pem",
    ".key",
    ".p12",
    ".pfx",
    ".jks",
    ".keystore",
    ".crt",
    ".cer",
    ".der",
    ".kdbx",
    ".tfvars",
    ".tfstate",
    ".ovpn",
    ".asc",
    ".gpg",
    ".ppk",
    ".p8",
    ".kubeconfig",
];
/// SSH keys (`id_ed25519.pub` included) and files of credentials.
const SECRET_PREFIXES: [&str; 5] = ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519", "credentials"];
/// The files of credentials of package registries, of the network, of git, of HTTP, docker,
/// direnv, PostgreSQL and kubernetes.
const SECRET_NAMES: [&str; 9] = [
    ".npmrc",
    ".pypirc",
    ".netrc",
    ".git-credentials",
    ".htpasswd",
    ".dockercfg",
    ".envrc",
    ".pgpass",
    "kubeconfig",
];
/// The keys of service accounts (`service-account*.json`): the prefix and the extension.
const SERVICE_ACCOUNT: (&str, &str) = ("service-account", ".json");
/// Part of a name: `client_secret.json`, `secrets.yml`.
const SECRET_PART: &str = "secret";
/// Folders whose every file is a secret.
const SECRET_DIRS: [&str; 4] = [".ssh", ".aws", ".gnupg", ".docker"];

/// Whether `path` (relative, `/`-separated, as git lists it) looks like a secret (NS-104, D6).
pub fn secret_like(path: &str) -> bool {
    let path = path.to_lowercase();
    let mut components: Vec<&str> = path.split('/').collect();
    let name = components.pop().unwrap_or_default();
    let env = name == ENV_NAME
        || name.starts_with(&format!("{ENV_NAME}.")) && !ENV_EXAMPLES.contains(&name);
    env || SECRET_EXTENSIONS.iter().any(|ext| name.ends_with(ext))
        || SECRET_PREFIXES
            .iter()
            .any(|prefix| name.starts_with(prefix))
        || SECRET_NAMES.contains(&name)
        || name.starts_with(SERVICE_ACCOUNT.0) && name.ends_with(SERVICE_ACCOUNT.1)
        || name.contains(SECRET_PART)
        || components.iter().any(|dir| SECRET_DIRS.contains(dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_utc_text_of_known_instants() {
        assert_eq!(utc_text(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_text(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(utc_text(1_797_864_919), "2026-12-21T14:55:19Z");
        assert_eq!(utc_text(4_102_444_799), "2099-12-31T23:59:59Z");
    }

    /// D7: compared as instants, whatever the fraction; an invalid one counts as after.
    #[test]
    fn opened_after_compares_instants_not_text() {
        let round = "2026-12-22T10:00:00.5Z";
        assert!(opened_after("2026-12-22T10:00:01Z", round));
        assert!(opened_after("2026-12-22T10:00:00.51Z", round));
        assert!(!opened_after("2026-12-22T10:00:00Z", round));
        assert!(!opened_after("2026-12-22T10:00:00.500Z", round));
        // As text, "…00Z" > "…00.5Z" ('Z' after '.'): the instant says before.
        assert!(!opened_after(
            "2026-12-22T10:00:00Z",
            "2026-12-22T10:00:00.000000001Z"
        ));
        assert!(opened_after("2026-12-22T09:00:00+01:00", round));
        assert!(opened_after("ontem", round));
    }

    /// NS-104, F1: the table of the plan, plus one case of each rule.
    #[test]
    fn the_names_that_look_like_a_secret() {
        for path in [
            ".env",
            ".ENV.local",
            "app/.env.production",
            "a/b/prod.PEM",
            "server.key",
            "cert.p12",
            "cert.pfx",
            "store.jks",
            "release.keystore",
            "ca.crt",
            "ca.cer",
            "ca.der",
            "senhas.kdbx",
            "prod.tfvars",
            "terraform.tfstate",
            "vpn.ovpn",
            "chave.asc",
            "backup.gpg",
            "id_rsa",
            "id_dsa",
            "id_ecdsa",
            "id_ed25519.pub",
            ".npmrc",
            ".pypirc",
            ".netrc",
            ".git-credentials",
            ".htpasswd",
            ".dockercfg",
            "config/credentials.json",
            "Credentials",
            "client_secret.json",
            "secrets.yml",
            "src/secret_like.rs",
            "x/.ssh/config",
            ".aws/config",
            "home/.gnupg/pubring.kbx",
            ".docker/config.json",
            // Review of the NS-104, problem 4 (decision of the analyst, 2026-12-22).
            ".envrc",
            "app/.ENVRC",
            ".pgpass",
            "servidor.ppk",
            "AuthKey_ABC123.p8",
            "kubeconfig",
            "cluster.kubeconfig",
            "service-account.json",
            "infra/service-account-prod.json",
        ] {
            assert!(secret_like(path), "{path}");
        }
        for path in [
            ".env.example",
            ".env.sample",
            "a/.ENV.Template",
            "src/main.rs",
            "README.md",
            "environment.rs",
            ".envrc.md",
            "kubeconfig.md",
            "service-accounts.md",
            "keys.rs",
            // The rules of the name are of the file only (decision of the analyst, 2026-12-22).
            "keys.pem/readme.txt",
            "config/secrets/app.yml",
            "docs/ssh.md",
            "my_id_rsa_notes.md",
            "mycredentials.txt",
        ] {
            assert!(!secret_like(path), "{path}");
        }
    }
}

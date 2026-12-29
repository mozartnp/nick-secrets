//! The capture of the reviewed code with the real git (NS-104, plan 5, F3): repositories in
//! temporary dirs, with the isolated git of `common::git`, the capture included.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::git::{git, git_out, isolated};
use nick::snapshot::{
    CodeVersion, Git, Outcome, Round, TIME_LIMIT_MESSAGE, VersionError, capture_with, code_version,
    create_reference, reference, saved_with,
};

const KEY: &str = "NS-7";
const AT: &str = "2026-12-22T10:00:00Z";
const REVIEW: &str = "<!-- nick-review\nrodada: 1\ngravada_em: 2026-12-22T10:00:00Z\n\
    resultado: reprovado\nalta: 1\nmédia: 1\nbaixa: 0\n-->\n# Review\n\n\
    - (alta) Falta validar o ID\n- (média) Teste fraco\n";

fn test_git() -> Git {
    Git {
        env: isolated(),
        ..Git::default()
    }
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A temporary dir (canonical) with an empty repository `repo` in it.
fn empty_repo() -> (tempfile::TempDir, PathBuf, Git) {
    let tmp = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(tmp.path()).unwrap();
    let root = base.join("repo");
    fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "-q"]);
    let g = test_git();
    (tmp, root, g)
}

/// `empty_repo` with a first commit of `README.md`, `src/main.rs`, `src/old.rs` and a
/// `.gitignore` that ignores `*.log`, and the `.nick/` tree of the nick (its `.gitignore` ignores
/// the docs).
fn repo() -> (tempfile::TempDir, PathBuf, Git) {
    let (tmp, root, g) = empty_repo();
    write(&root, "README.md", "# repo\n");
    write(&root, "src/main.rs", "fn main() {}\n");
    write(&root, "src/old.rs", "// old\n");
    write(&root, ".gitignore", "*.log\n");
    nick::docs::prepare_nick_dir(&root).unwrap();
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "primeiro"]);
    write_review(&root, REVIEW);
    (tmp, root, g)
}

fn write_review(project: &Path, text: &str) {
    write(project, &nick::docs::review_path(KEY), text);
}

fn round(number: usize) -> Round<'static> {
    Round {
        number,
        at: AT,
        declared: [1, 1, 0],
    }
}

fn capture(g: &Git, project: &Path, number: usize) -> Outcome {
    capture_with(g, project, KEY, round(number), REVIEW.as_bytes())
}

fn saved_ref(outcome: &Outcome) -> &str {
    match outcome {
        Outcome::Saved { reference, .. } => reference,
        other => panic!("not saved: {other:?}"),
    }
}

/// The files of the commit of `r`.
fn files(root: &Path, r: &str) -> Vec<String> {
    git(root, &["ls-tree", "-r", "--name-only", r])
        .lines()
        .map(str::to_string)
        .collect()
}

fn show(root: &Path, r: &str, path: &str) -> String {
    git(root, &["show", &format!("{r}:{path}")])
}

/// What the capture must never change (criterion 2): the status (with the untracked and the
/// ignored), the stash, the branches, the tags, `HEAD`, and the bytes and the mtime of the index.
fn state(
    root: &Path,
) -> (
    String,
    String,
    String,
    String,
    Vec<u8>,
    std::time::SystemTime,
) {
    let index = root.join(".git/index");
    (
        git(
            root,
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--untracked-files=all",
                "--ignored",
            ],
        ),
        git(root, &["stash", "list"]),
        git(
            root,
            &["for-each-ref", "refs/heads", "refs/tags", "refs/stash"],
        ),
        git(root, &["rev-parse", "HEAD"]),
        fs::read(&index).unwrap(),
        fs::metadata(&index).unwrap().modified().unwrap(),
    )
}

/// F3.1 and F3.2: a staged change and another one over it in the tree, a file deleted, an
/// untracked one, an ignored one, a stash entry and a tag. Nothing of the project changes, and
/// the commit has the tree as it is (not the staged version), the `review.md` and the defects.
#[test]
fn the_capture_saves_the_tree_and_changes_nothing() {
    let (_tmp, root, g) = repo();
    write(&root, "stash.txt", "guardado\n");
    git(&root, &["add", "stash.txt"]);
    git(&root, &["stash", "-q"]);
    git(&root, &["tag", "v1"]);
    write(&root, "src/main.rs", "fn main() { staged(); }\n");
    git(&root, &["add", "src/main.rs"]);
    write(&root, "src/main.rs", "fn main() { tree(); }\n");
    fs::remove_file(root.join("src/old.rs")).unwrap();
    write(&root, "src/new.rs", "// new\n");
    write(&root, "debug.log", "ignorado\n");
    let head = git(&root, &["rev-parse", "HEAD"]);
    let before = state(&root);
    let outcome = capture(&g, &root, 1);
    assert_eq!(
        outcome,
        Outcome::Saved {
            reference: "refs/nick/review/NS-7/1".into(),
            skipped: vec![],
            mirrors: vec![],
        }
    );
    assert_eq!(state(&root), before);
    let r = saved_ref(&outcome);
    let review = format!(".nick/docs/{KEY}/review.md");
    let defects = format!(".nick/docs/{KEY}/defeitos-rodada-1.md");
    let mut expected = vec![
        ".gitignore",
        ".nick/.gitignore",
        defects.as_str(),
        review.as_str(),
        "README.md",
        "src/main.rs",
        "src/new.rs",
    ];
    if root.join(".nick/nick.conf").exists() {
        expected.push(".nick/nick.conf");
    }
    let mut got = files(&root, r);
    got.sort();
    expected.sort();
    assert_eq!(got, expected);
    assert_eq!(show(&root, r, "src/main.rs"), "fn main() { tree(); }\n");
    assert_eq!(show(&root, r, &review), REVIEW);
    assert_eq!(
        show(&root, r, &defects),
        nick::docs::defects_document(
            KEY,
            1,
            [1, 1, 0],
            &nick::docs::review_defects(REVIEW.as_bytes())
        )
    );
    assert!(show(&root, r, &defects).contains("- [ ] (alta) Falta validar o ID\n"));
    assert_eq!(git(&root, &["rev-parse", &format!("{r}^")]), head);
    let message = git(&root, &["log", "-1", "--format=%B", r]);
    // `%B` ends with a blank line of its own.
    let lines: Vec<&str> = message.trim_end().lines().collect();
    assert_eq!(lines[0], "nick: código revisado - NS-7, rodada 1 reprovada");
    assert_eq!(lines[1], "");
    assert_eq!(lines[2], "ticket: NS-7");
    assert_eq!(lines[3], "rodada: 1");
    assert_eq!(lines[4], format!("gravada_em: {AT}"));
    let captured = lines[5].strip_prefix("capturado_em: ").unwrap();
    assert!(
        captured.len() == 20 && captured.ends_with('Z') && captured.as_bytes()[10] == b'T',
        "{captured}"
    );
    assert_eq!(lines[6], format!("origem: main {}", head.trim()));
    assert_eq!(lines.len(), 7, "{message}");
    assert_eq!(
        git(&root, &["log", "-1", "--format=%an <%ae>|%cn <%ce>", r]).trim(),
        "nick <nick@localhost>|nick <nick@localhost>"
    );
    // A detached HEAD is named so.
    git(&root, &["checkout", "-q", "--detach"]);
    let outcome = capture(&g, &root, 2);
    let message = git(&root, &["log", "-1", "--format=%B", saved_ref(&outcome)]);
    assert!(
        message.contains(&format!("origem: HEAD destacado {}", head.trim())),
        "{message}"
    );
}

/// F3.3: untracked files with the face of a secret stay out and are named; a tracked one changed
/// keeps the version of `HEAD` (D2) and is named too; an example of `.env` goes in.
#[test]
fn the_secrets_stay_out() {
    let (_tmp, root, g) = repo();
    write(&root, "config/secrets.yml", "senha: velha\n");
    git(&root, &["add", "config/secrets.yml"]);
    git(&root, &["commit", "-qm", "segredo"]);
    write(&root, "config/secrets.yml", "senha: nova\n");
    write(&root, ".env", "TOKEN=1\n");
    write(&root, "deploy.pem", "-----BEGIN-----\n");
    write(&root, "id_rsa", "chave\n");
    write(&root, ".env.example", "TOKEN=\n");
    let outcome = capture(&g, &root, 1);
    let Outcome::Saved {
        reference, skipped, ..
    } = &outcome
    else {
        panic!("{outcome:?}");
    };
    assert_eq!(
        skipped,
        &[".env", "config/secrets.yml", "deploy.pem", "id_rsa"]
    );
    let got = files(&root, reference);
    for out in [".env", "deploy.pem", "id_rsa"] {
        assert!(!got.contains(&out.to_string()), "{out}");
    }
    assert!(got.contains(&".env.example".to_string()));
    assert_eq!(
        show(&root, reference, "config/secrets.yml"),
        "senha: velha\n"
    );
    let message = git(&root, &["log", "-1", "--format=%B", reference]);
    assert!(
        message
            .lines()
            .any(|l| l == "fora_por_parecer_segredo: .env, config/secrets.yml, deploy.pem, id_rsa"),
        "{message}"
    );
    assert!(!message.contains("TOKEN"), "{message}");
}

/// F3.4: the second capture of a round is `AlreadySaved` and the ref stays; the ref created by
/// another capture between the check and the `update-ref` is `AlreadySaved` too.
#[test]
fn a_round_is_saved_once() {
    let (_tmp, root, g) = repo();
    assert_eq!(saved_with(&g, &root, KEY, 1), Some(false));
    let first = capture(&g, &root, 1);
    let r = saved_ref(&first).to_string();
    let commit = git(&root, &["rev-parse", &r]);
    write(&root, "src/main.rs", "fn main() { mudou(); }\n");
    assert_eq!(capture(&g, &root, 1), Outcome::AlreadySaved);
    assert_eq!(git(&root, &["rev-parse", &r]), commit);
    assert_eq!(saved_with(&g, &root, KEY, 1), Some(true));
    // The race of step 10: the ref appeared after the check.
    let head = git(&root, &["rev-parse", "HEAD"]);
    let other = reference(KEY, 9);
    git(&root, &["update-ref", &other, head.trim()]);
    assert_eq!(
        create_reference(&g, &root, &other, commit.trim()),
        Ok(false)
    );
    assert_eq!(git(&root, &["rev-parse", &other]), head);
    assert_eq!(
        create_reference(&g, &root, &reference(KEY, 10), commit.trim()),
        Ok(true)
    );
    assert_eq!(git(&root, &["rev-parse", &reference(KEY, 10)]), commit);
}

/// F3.5: a plain folder is `NotGit`, a PATH without git is `Failed`, and neither writes in it.
#[test]
fn without_git_nothing_is_written() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = fs::canonicalize(tmp.path()).unwrap().join("p");
    write(&dir, &nick::docs::review_path(KEY), REVIEW);
    let before = common::snapshot(&dir);
    let g = test_git();
    assert_eq!(capture(&g, &dir, 1), Outcome::NotGit);
    assert_eq!(saved_with(&g, &dir, KEY, 1), None);
    let mut no_git = g.clone();
    no_git
        .env
        .push(("PATH".into(), tmp.path().join("vazio").into_os_string()));
    let (_repo_tmp, root, _) = repo();
    for project in [&dir, &root] {
        match capture(&no_git, project, 1) {
            Outcome::Failed(message) => assert!(!message.is_empty()),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(common::snapshot(&dir), before);
    assert_eq!(git(&root, &["for-each-ref", "refs/nick"]), "");
    // An invalid key never becomes part of a ref.
    match capture_with(&g, &root, "../x", round(1), b"") {
        Outcome::Failed(_) => {}
        other => panic!("{other:?}"),
    }
}

/// F3.6: a repository with no commit: the commit has no parent, and the message says so.
#[test]
fn a_repository_without_commits() {
    let (_tmp, root, g) = empty_repo();
    write(&root, "a.txt", "a\n");
    write_review(&root, REVIEW);
    let outcome = capture(&g, &root, 1);
    let r = saved_ref(&outcome);
    assert!(
        !git_out(&root, &["rev-parse", "-q", "--verify", &format!("{r}^")])
            .status
            .success()
    );
    assert!(files(&root, r).contains(&"a.txt".to_string()));
    let message = git(&root, &["log", "-1", "--format=%B", r]);
    assert!(message.contains("origem: main sem commit\n"), "{message}");
    assert_eq!(
        git(&root, &["status", "--porcelain"]),
        "?? .nick/\n?? a.txt\n"
    );
}

/// F3.7: the hooks of the project never run.
#[test]
fn the_hooks_do_not_run() {
    let (tmp, root, g) = repo();
    let marker = tmp.path().join("marcador");
    for hook in ["reference-transaction", "post-index-change", "pre-commit"] {
        let path = root.join(".git/hooks").join(hook);
        fs::write(
            &path,
            format!("#!/bin/sh\necho {hook} >> '{}'\n", marker.display()),
        )
        .unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    // Positive control: the hook runs for a git of the operator.
    git(&root, &["update-ref", "refs/controle", "HEAD"]);
    assert!(marker.exists());
    fs::remove_file(&marker).unwrap();
    write(&root, "src/main.rs", "fn main() { mudou(); }\n");
    saved_ref(&capture(&g, &root, 1));
    assert!(!marker.exists());
}

/// F3.8: the refs of the nick never leave the machine by a common push nor by a clone; a mirror
/// remote is named in the outcome.
#[test]
fn the_refs_do_not_leave_by_push_or_clone() {
    let (tmp, root, g) = repo();
    let remote = tmp.path().join("remote.git");
    git(
        tmp.path(),
        &["init", "-q", "--bare", remote.to_str().unwrap()],
    );
    git(
        &root,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(&root, &["tag", "v1"]);
    saved_ref(&capture(&g, &root, 1));
    for args in [
        &["push", "-q", "origin", "main"][..],
        &["push", "-q", "--all", "origin"],
        &["push", "-q", "--tags", "origin"],
    ] {
        git(&root, args);
    }
    assert_eq!(git(&remote, &["for-each-ref", "refs/nick"]), "");
    assert_ne!(git(&remote, &["for-each-ref", "refs/heads"]), "");
    let clone = tmp.path().join("clone");
    git(
        tmp.path(),
        &[
            "clone",
            "-q",
            root.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    assert_eq!(git(&clone, &["for-each-ref", "refs/nick"]), "");
    git(&root, &["config", "remote.origin.mirror", "true"]);
    match capture(&g, &root, 2) {
        Outcome::Saved { mirrors, .. } => assert_eq!(mirrors, ["origin"]),
        other => panic!("{other:?}"),
    }
}

/// F3.9: a project in a subfolder of the repository: the whole repository is saved, and the
/// path of the `review.md` is relative to the top.
#[test]
fn a_project_in_a_subfolder() {
    let (_tmp, root, g) = repo();
    let project = root.join("modulos/app");
    write(&project, "lib.rs", "// lib\n");
    write_review(&project, REVIEW);
    write(&root, "fora.txt", "fora do projeto\n");
    let outcome = capture(&g, &project, 1);
    let got = files(&root, saved_ref(&outcome));
    for path in [
        "modulos/app/.nick/docs/NS-7/review.md",
        "modulos/app/.nick/docs/NS-7/defeitos-rodada-1.md",
        "modulos/app/lib.rs",
        "fora.txt",
    ] {
        assert!(got.contains(&path.to_string()), "{path}: {got:?}");
    }
}

/// F3.10: more untracked names than a pipe holds end in time: the runner drains the stdout.
#[test]
fn many_files_end_in_time() {
    let (_tmp, root, g) = repo();
    let dir = root.join("muitos");
    fs::create_dir_all(&dir).unwrap();
    let long = "n".repeat(120);
    for i in 0..5000 {
        fs::write(dir.join(format!("{long}{i:05}.txt")), "x").unwrap();
    }
    let started = Instant::now();
    let outcome = capture(&g, &root, 1);
    assert!(started.elapsed() < Duration::from_secs(15));
    assert_eq!(
        files(&root, saved_ref(&outcome))
            .iter()
            .filter(|f| f.starts_with("muitos/"))
            .count(),
        5000
    );
}

/// F3.11: a git that sleeps is killed with its group at the limit of a command.
#[test]
fn a_git_that_sleeps_is_killed_in_time() {
    let tmp = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(tmp.path()).unwrap();
    let pid_file = base.join("pid");
    let script = base.join("git");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\nsleep 30 &\necho $! > '{}'\nwait\n",
            pid_file.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let project = base.join("p");
    fs::create_dir_all(&project).unwrap();
    let g = Git {
        program: script.into_os_string(),
        ..test_git()
    };
    let started = Instant::now();
    assert_eq!(
        capture(&g, &project, 1),
        Outcome::Failed(TIME_LIMIT_MESSAGE.into())
    );
    assert!(started.elapsed() < Duration::from_secs(6));
    let pid = fs::read_to_string(&pid_file).unwrap();
    let stat = PathBuf::from(format!("/proc/{}/stat", pid.trim()));
    let deadline = Instant::now() + Duration::from_secs(2);
    while fs::read_to_string(&stat).is_ok_and(|s| !s.contains(") Z ")) {
        assert!(Instant::now() < deadline, "the sleep of the group lives on");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Review of the NS-104, problem 5: the temporary index starts from a copy of the one of the
/// project (`read-tree -m HEAD`), so the refresh reads only what changed. A tracked file that did
/// not change and that git cannot read proves it: read, it would fail the capture.
#[test]
fn an_unchanged_tracked_file_is_not_read_again() {
    let (_tmp, root, g) = repo();
    let probe = root.join("src/old.rs");
    fs::set_permissions(&probe, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(&probe).is_ok() {
        // Root reads anyway: the case proves nothing.
        return;
    }
    // The chmod changes the ctime only; without this git would read the file to compare it.
    git(&root, &["config", "core.trustctime", "false"]);
    // "Racy git": a file changed in the same second as the index that the copy writes is read
    // again, rightly (git compares seconds); the capture runs in a later second.
    std::thread::sleep(Duration::from_millis(1100));
    write(&root, "src/main.rs", "fn main() { mudou(); }\n");
    let before = state(&root);
    let outcome = capture(&g, &root, 1);
    fs::set_permissions(&probe, fs::Permissions::from_mode(0o644)).unwrap();
    let r = saved_ref(&outcome);
    assert_eq!(show(&root, r, "src/old.rs"), "// old\n");
    assert_eq!(show(&root, r, "src/main.rs"), "fn main() { mudou(); }\n");
    fs::set_permissions(&probe, fs::Permissions::from_mode(0o000)).unwrap();
    assert_eq!(state(&root), before);
    fs::set_permissions(&probe, fs::Permissions::from_mode(0o644)).unwrap();
}

/// Review of the NS-104, problem 5: an index of the project that the copy cannot start from (a
/// merge with a conflict) falls back to the index of `HEAD` alone, and still changes nothing.
#[test]
fn an_index_with_a_conflict_is_not_a_failure() {
    let (_tmp, root, g) = repo();
    git(&root, &["checkout", "-qb", "outra"]);
    write(&root, "README.md", "# outra\n");
    git(&root, &["commit", "-qam", "outra"]);
    git(&root, &["checkout", "-q", "main"]);
    write(&root, "README.md", "# main\n");
    git(&root, &["commit", "-qam", "main"]);
    assert!(!git_out(&root, &["merge", "-q", "outra"]).status.success());
    let before = state(&root);
    let outcome = capture(&g, &root, 1);
    assert!(show(&root, saved_ref(&outcome), "README.md").contains("<<<<<<<"));
    assert_eq!(state(&root), before);
}

// ---- the version of the code (NS-96) ----

fn version(g: &Git, project: &Path) -> CodeVersion {
    code_version(g, project).unwrap()
}

/// The files of the object database of `root`, sorted.
fn objects(root: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![root.join(".git/objects")];
    let mut found = Vec::new();
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// The same content has the same tree, whatever its state in git; an edit of a tracked file, a
/// new untracked one and a deleted one change it. Nothing of the project is written, not even an
/// object of git.
#[test]
fn the_version_changes_with_the_code_and_only_with_it() {
    let (_tmp, root, g) = repo();
    let clean = version(&g, &root);
    assert!(!clean.dirty);
    assert_eq!(clean.branch.as_deref(), Some("main"));
    assert_eq!(
        clean.head.as_deref(),
        Some(git(&root, &["rev-parse", "HEAD"]).trim())
    );
    assert_eq!(version(&g, &root), clean, "the same twice");
    write(&root, "src/main.rs", "fn main() { a(); }\n");
    let edited = version(&g, &root);
    assert!(edited.dirty);
    assert_ne!(edited.tree, clean.tree);
    write(&root, "src/new.rs", "// new\n");
    let added = version(&g, &root);
    assert_ne!(added.tree, edited.tree);
    fs::remove_file(root.join("src/old.rs")).unwrap();
    let removed = version(&g, &root);
    assert_ne!(removed.tree, added.tree);
    let (before, stored) = (state(&root), objects(&root));
    assert_eq!(version(&g, &root), removed);
    assert_eq!(state(&root), before);
    assert_eq!(objects(&root), stored, "no object left in the project");
    assert_eq!(git(&root, &["for-each-ref", "refs/nick"]), "");
    // Committed, the same code keeps its tree: only the commit changes.
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "segundo"]);
    let committed = version(&g, &root);
    assert_eq!(committed.tree, removed.tree);
    assert!(!committed.dirty);
    assert_ne!(committed.head, removed.head);
    // Back to the first content, the first tree.
    git(&root, &["checkout", "-q", "HEAD~1"]);
    let detached = version(&g, &root);
    assert_eq!(detached.tree, clean.tree);
    assert_eq!(detached.branch, None, "HEAD detached");
}

/// The `.nick/` of the project (the logs of the suite, the review, the prints) and the ignored
/// files are not code; a file that looks like a secret stays out too.
#[test]
fn the_version_ignores_the_nick_folder_the_ignored_and_the_secrets() {
    let (_tmp, root, g) = repo();
    // A project that versions the docs of the nick.
    write(&root, ".nick/.gitignore", "");
    write(&root, ".nick/docs/NS-7/plan.md", "plano\n");
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "docs"]);
    let before = version(&g, &root);
    write(&root, ".nick/docs/NS-7/suite/1-1.log", "saída\n");
    write(&root, ".nick/docs/NS-7/plan.md", "plano 2\n");
    write_review(&root, "outro\n");
    write(&root, "debug.log", "ignorado\n");
    write(&root, ".env", "SENHA=1\n");
    assert_eq!(version(&g, &root), before);
    // Committed, the docs change the commit, never the version of the code.
    git(&root, &["add", ".nick"]);
    git(&root, &["commit", "-qm", "mais docs"]);
    assert_eq!(version(&g, &root).tree, before.tree);
    // Another folder with the same name, out of the root of the project, is code.
    write(&root, "x/.nick/a.txt", "a\n");
    assert_ne!(version(&g, &root).tree, before.tree);
}

/// A project in a folder of the repository: its own `.nick/` stays out.
#[test]
fn the_version_of_a_project_in_a_subfolder() {
    let (_tmp, root, g) = repo();
    let project = root.join("modulos/app");
    write(&project, "lib.rs", "// lib\n");
    let before = version(&g, &project);
    write(&project, ".nick/docs/NS-7/suite/1-1.log", "saída\n");
    assert_eq!(version(&g, &project), before);
    write(&project, "lib.rs", "// lib 2\n");
    assert_ne!(version(&g, &project).tree, before.tree);
}

#[test]
fn the_version_without_a_commit_or_without_git() {
    let (_tmp, root, g) = empty_repo();
    write(&root, "a.txt", "a\n");
    let first = version(&g, &root);
    assert_eq!(first.head, None);
    assert_eq!(first.branch.as_deref(), Some("main"));
    assert!(first.dirty);
    let outside = root.parent().unwrap().join("fora");
    fs::create_dir_all(&outside).unwrap();
    assert_eq!(code_version(&g, &outside), Err(VersionError::NotGit));
    let broken = Git {
        program: "/nao-existe/git".into(),
        ..test_git()
    };
    assert!(matches!(
        code_version(&broken, &root),
        Err(VersionError::Failed(_))
    ));
}

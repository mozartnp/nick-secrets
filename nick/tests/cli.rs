//! Integration test of the command line: `nick --version` is the only accepted argument, and
//! any other one is refused with the usage, in the pattern of bin/nick-init. None of these
//! cases opens the TUI nor touches the state directory.

use std::process::Command;

fn nick(args: &[&str]) -> std::process::Output {
    let dir = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_nick"))
        .args(args)
        .env("HOME", dir.path().join("home"))
        .env("XDG_STATE_HOME", dir.path().join("state"))
        .output()
        .unwrap()
}

#[test]
fn version_prints_the_package_version_and_the_commit() {
    let out = nick(&["--version"]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout, format!("nick {}\n", nick::version::long()));
    assert!(
        stdout.starts_with(&format!("nick {} (commit ", env!("CARGO_PKG_VERSION"))),
        "{stdout}"
    );
    assert!(out.stderr.is_empty());
    // Built from a git checkout with a commit: the hash is the one of HEAD (NS-52).
    let head = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output();
    if let Ok(head) = head
        && head.status.success()
    {
        let hash = String::from_utf8_lossy(&head.stdout).trim().to_string();
        assert!(
            stdout.ends_with(&format!("(commit {hash})\n")),
            "{stdout} vs {hash}"
        );
    }
}

#[test]
fn an_unknown_argument_is_refused_with_the_usage() {
    let out = nick(&["--help"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "Erro: argumento desconhecido: '--help'\nUso: nick\n"
    );
}

#[test]
fn version_with_another_argument_is_refused() {
    let out = nick(&["--version", "x"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "Erro: argumento desconhecido: 'x'\nUso: nick\n"
    );
}

/// A database migrated by a newer nick (its `user_version` above the last migration this one
/// knows) is refused with the message and the code 1, and its bytes are left as they were: the
/// policy of migrations of the NS-31, through the binary (NS-52: two nicks, one database).
#[test]
fn a_database_newer_than_this_nick_is_refused_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path().join("state");
    let db_path = state.join("nick/nick.db");
    // The last version this nick knows: the one of a database it creates.
    nick::paths::create_state_dir(db_path.parent().unwrap()).unwrap();
    drop(nick::db::Db::open(&db_path).unwrap());
    let known: i64 = rusqlite::Connection::open(&db_path)
        .unwrap()
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert!(known > 0);
    let newer = known + 1;
    rusqlite::Connection::open(&db_path)
        .unwrap()
        .execute_batch(&format!("PRAGMA user_version = {newer};"))
        .unwrap();
    let before = std::fs::read(&db_path).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_nick"))
        .env_clear()
        .env("HOME", dir.path().join("home"))
        .env("XDG_STATE_HOME", &state)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty(), "the TUI never opened");
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        format!(
            "Erro: o banco {} está na versão {newer}, mais nova que a deste nick ({known}). \
             Atualize o nick.\n",
            db_path.display()
        )
    );
    assert!(
        std::fs::read(&db_path).unwrap() == before,
        "the database was not written"
    );
}

// ---- the hidden bridge (NS-77): `nick __bridge config load|legacy-check` ----

/// Runs the binary with `args` (bytes allowed) and a clean environment.
fn bridge(args: &[&std::ffi::OsStr]) -> std::process::Output {
    let dir = tempfile::tempdir().unwrap();
    Command::new(env!("CARGO_BIN_EXE_nick"))
        .args(args)
        .env_clear()
        .env("HOME", dir.path().join("home"))
        .env("XDG_STATE_HOME", dir.path().join("state"))
        .output()
        .unwrap()
}

fn os(value: &str) -> &std::ffi::OsStr {
    std::ffi::OsStr::new(value)
}

#[test]
fn bridge_config_load_prints_the_assigned_keys_and_the_warnings() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("nick.conf");
    std::fs::write(
        &file,
        "TDD_ENABLED=\"false\"\nSTACK_DESCRIPTION=\"a $(id) `x` \\\\\"\nJIRA_URL=\"1\"\n\
         JIRA_URL=\"2\"\nSENTRY_ENABLED=\"sim\"\nJIRA_ENABLED=true\n",
    )
    .unwrap();
    let out = bridge(&[os("__bridge"), os("config"), os("load"), file.as_os_str()]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "STACK_DESCRIPTION=a $(id) `x` \\\\\nSENTRY_ENABLED=sim\nJIRA_URL=2\nTDD_ENABLED=false\n",
        "the assigned keys, in the order of the registry, with the last value"
    );
    let path = file.display();
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        format!(
            "Aviso: {path}:5: valor \"sim\" inválido para SENTRY_ENABLED (valores aceitos: \
             \"true\", \"false\" ou \"\") — a opção está desligada.\n\
             Aviso: {path}:6: linha de JIRA_ENABLED ignorada (formato esperado: \
             JIRA_ENABLED=\"valor\", sem aspas duplas dentro do valor)\n\
             Aviso: {path} não tem todas as chaves da configuração — cada chave ausente funciona \
             como o valor sugerido abaixo. Adicione ao arquivo:\n  PERMISSION_ENABLED=\"false\"\n  \
             # PRODUCTION_ENABLED: a pergunta de impacto em produção está desligada no prompt do \
             PO. Use \"true\" para ligá-la ou \"false\" para mantê-la desligada.\n  \
             PRODUCTION_ENABLED=\"false\"\n  JAIL_ENABLED=\"false\"\n  JAIL_CLIPBOARD=\"\"\n  \
             JAIL_FORWARD_PORTS=\"\"\n  JAIL_ALLOW_HOSTS=\"\"\n"
        )
    );
}

/// The values and the path are bytes: what is not UTF-8 goes through untouched.
#[test]
fn bridge_config_load_keeps_the_bytes() {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().unwrap();
    let file = dir
        .path()
        .join(std::ffi::OsStr::from_bytes(b"n\xffck.conf"));
    std::fs::write(&file, b"JIRA_URL=\"\xfe\xff \r x\"\n").unwrap();
    let out = bridge(&[os("__bridge"), os("config"), os("load"), file.as_os_str()]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"JIRA_URL=\xfe\xff \r x\n");
    let mut prefix = b"Aviso: ".to_vec();
    prefix.extend_from_slice(file.as_os_str().as_bytes());
    prefix.extend_from_slice(" não tem todas".as_bytes());
    assert!(out.stderr.starts_with(&prefix));
}

/// A file with no accepted line prints nothing on stdout.
#[test]
fn bridge_config_load_of_an_empty_file_prints_only_the_warning() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("nick.conf");
    std::fs::write(&file, "").unwrap();
    let out = bridge(&[os("__bridge"), os("config"), os("load"), file.as_os_str()]);
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&out.stderr)
            .matches("Aviso:")
            .count(),
        1
    );
}

/// A file that can't be read: an error with the path and exit 1, nothing on stdout.
#[test]
fn bridge_config_load_of_an_unreadable_file_fails() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("nao-existe.conf");
    let out = bridge(&[os("__bridge"), os("config"), os("load"), file.as_os_str()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.starts_with(&format!("Erro: não consegui ler {}: ", file.display())),
        "{stderr}"
    );
    assert!(stderr.ends_with(".\n"), "{stderr}");
}

#[test]
fn bridge_config_legacy_check_follows_the_old_file() {
    let dir = tempfile::tempdir().unwrap();
    let proj = dir.path().join("p q");
    std::fs::create_dir_all(proj.join(".nick")).unwrap();
    let run = || {
        bridge(&[
            os("__bridge"),
            os("config"),
            os("legacy-check"),
            proj.as_os_str(),
        ])
    };
    // No old file.
    let out = run();
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
    // Only the old one.
    std::fs::write(proj.join(".nick.conf"), "x").unwrap();
    let out = run();
    let p = proj.display();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        format!(
            "Erro: a configuração do projeto agora fica em .nick/nick.conf, e {p}/.nick.conf não \
             é mais lido.\nMova o arquivo e rode de novo (na raiz do projeto):\n  mkdir -p .nick \
             && mv .nick.conf .nick/nick.conf\nDepois, versione .nick/nick.conf e o \
             .nick/.gitignore que o nick cria na próxima execução.\n"
        )
    );
    // Both: a warning, exit 0.
    std::fs::write(proj.join(".nick/nick.conf"), "").unwrap();
    let out = run();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        format!(
            "Aviso: {p}/.nick.conf não é mais lido — a configuração vem de {p}/.nick/nick.conf. \
             Apague o arquivo antigo.\n"
        )
    );
    assert_eq!(
        std::fs::read(proj.join(".nick.conf")).unwrap(),
        b"x",
        "untouched"
    );
}

/// A wrong use of the bridge is an internal error, with the code 2.
#[test]
fn a_wrong_use_of_the_bridge_exits_with_2() {
    for args in [
        &["__bridge"][..],
        &["__bridge", "config"],
        &["__bridge", "x", "load", "/f"],
        &["__bridge", "config", "load"],
        &["__bridge", "config", "load", "/a", "/b"],
        &["__bridge", "config", "legacy-check"],
        &["__bridge", "config", "legacy-check", "/a", "/b"],
        &["__bridge", "config", "other", "/a"],
    ] {
        let args: Vec<&std::ffi::OsStr> = args.iter().map(|a| os(a)).collect();
        let out = bridge(&args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.starts_with("Erro: uso interno do nick: "),
            "{args:?}: {stderr}"
        );
        assert_eq!(stderr.lines().count(), 1, "{stderr}");
    }
}

/// The bridge is hidden: the usage, the refusal of an unknown argument and --version are those
/// of before, and `__bridge` after another argument is just an unknown argument.
#[test]
fn the_bridge_is_hidden() {
    let out = nick(&["--help"]);
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "Erro: argumento desconhecido: '--help'\nUso: nick\n"
    );
    let out = nick(&["--version", "__bridge"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "Erro: argumento desconhecido: '__bridge'\nUso: nick\n"
    );
    let out = nick(&["--version"]);
    assert!(!String::from_utf8_lossy(&out.stdout).contains("bridge"));
}

// ---- the piece `prompt` of the bridge (NS-78): render, jira-id-valid, resume-notice, logs-dir,
// legacy-plan ----

use std::os::unix::ffi::OsStrExt;

/// Runs the bridge with `args`, the cwd at `cwd` and `env` added to the clean environment.
fn bridge_in(
    args: &[&std::ffi::OsStr],
    cwd: &std::path::Path,
    env: &[(&str, &std::ffi::OsStr)],
) -> std::process::Output {
    let dir = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_nick"));
    command
        .args(args)
        .current_dir(cwd)
        .env_clear()
        .env("HOME", dir.path().join("home"))
        .env("XDG_STATE_HOME", dir.path().join("state"));
    for (key, value) in env {
        command.env(key, value);
    }
    command.output().unwrap()
}

/// The 12 options of `render`, in the order of the usage, with a value each.
const RENDER_OPTIONS: [&str; 12] = [
    "--title",
    "--description",
    "--jira-id",
    "--jira-link",
    "--sentry-link",
    "--plan-path",
    "--review-path",
    "--stack-description",
    "--sentry-enabled",
    "--permission-enabled",
    "--production-enabled",
    "--tdd-enabled",
];

/// `__bridge prompt render <kind>` with `values` for the 12 options, in order.
fn render_args(kind: &str, values: &[&[u8]; 12]) -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = ["__bridge", "prompt", "render", kind]
        .iter()
        .map(|a| a.into())
        .collect();
    for (option, value) in RENDER_OPTIONS.iter().zip(values) {
        args.push(option.into());
        args.push(std::ffi::OsStr::from_bytes(value).into());
    }
    args
}

fn refs(args: &[std::ffi::OsString]) -> Vec<&std::ffi::OsStr> {
    args.iter().map(|a| a.as_os_str()).collect()
}

#[test]
fn bridge_prompt_render_prints_the_prompt_of_prompt_rs() {
    use nick::prompt::{Answers, Flags};
    use nick::stages::StageType;
    let dir = tempfile::tempdir().unwrap();
    let values: [&[u8]; 12] = [
        "Título $HOME ${DESCRIPTION} \u{e1}".as_bytes(),
        b"linha 1\n\nlinha 3\r\n\t%s \\ `x` $(rm -rf x)\xff",
        b"SC-1",
        b"https://j/SC-1",
        b"https://s/1",
        b".nick/docs/SC-1/plan.md",
        b".nick/docs/SC-1/review.md",
        b"Bash e Rust",
        b"true",
        b"true",
        b"true",
        b"false",
    ];
    for kind in StageType::ALL {
        let out = bridge_in(&refs(&render_args(kind.key(), &values)), dir.path(), &[]);
        assert_eq!(out.status.code(), Some(0), "{}", kind.key());
        assert!(out.stderr.is_empty(), "{}", kind.key());
        let answers = Answers {
            title: values[0].to_vec(),
            description: values[1].to_vec(),
            jira_id: values[2].to_vec(),
            jira_link: values[3].to_vec(),
            sentry_link: values[4].to_vec(),
            plan_path: values[5].to_vec(),
            review_path: values[6].to_vec(),
        };
        let flags = Flags {
            stack_description: values[7].to_vec(),
            sentry_enabled: values[8].to_vec(),
            permission_enabled: values[9].to_vec(),
            production_enabled: values[10].to_vec(),
            tdd_enabled: values[11].to_vec(),
        };
        assert_eq!(
            out.stdout,
            nick::prompt::render(kind, &answers, &flags),
            "{}",
            kind.key()
        );
    }
    // Any order, and empty values.
    let mut args = render_args("po_discussion", &[b""; 12]);
    let tail = args.split_off(4);
    let mut pairs: Vec<_> = tail.chunks(2).map(|c| c.to_vec()).collect();
    pairs.reverse();
    args.extend(pairs.into_iter().flatten());
    let out = bridge_in(&refs(&args), dir.path(), &[]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        out.stdout,
        nick::prompt::render(
            StageType::PoDiscussion,
            &Answers::default(),
            &Flags::default()
        )
    );
}

/// A wrong use of `render` is an internal error (code 2), with nothing on stdout: an option
/// missing, repeated, unknown or without a value, and a type that doesn't exist.
#[test]
fn a_wrong_render_exits_with_2() {
    let dir = tempfile::tempdir().unwrap();
    let full = render_args("po", &[b"x"; 12]);
    let mut cases: Vec<Vec<std::ffi::OsString>> = Vec::new();
    // Each option missing.
    for i in 0..12 {
        let mut args = full.clone();
        args.drain(4 + 2 * i..6 + 2 * i);
        cases.push(args);
    }
    // Repeated, unknown, without a value, the type unknown or missing.
    let mut repeated = full.clone();
    repeated.extend(["--title".into(), "y".into()]);
    cases.push(repeated);
    let mut unknown = full.clone();
    unknown.extend(["--outra".into(), "y".into()]);
    cases.push(unknown);
    let mut no_value = full.clone();
    no_value.pop();
    cases.push(no_value);
    let mut bad_type = full.clone();
    bad_type[3] = "nenhum".into();
    cases.push(bad_type);
    let mut upper_type = full.clone();
    upper_type[3] = "PO".into();
    cases.push(upper_type);
    cases.push(full[..3].to_vec());
    let mut no_type = full[..3].to_vec();
    no_type.extend(full[4..].iter().cloned());
    cases.push(no_type);
    for args in cases {
        let out = bridge_in(&refs(&args), dir.path(), &[]);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.starts_with("Erro: uso interno do nick: "),
            "{args:?}: {stderr}"
        );
        assert_eq!(stderr.lines().count(), 1, "{stderr}");
    }
}

#[test]
fn bridge_prompt_jira_id_valid_is_the_rule_of_tickets_rs() {
    let dir = tempfile::tempdir().unwrap();
    let cases: [(&[u8], i32); 9] = [
        (b"SC-123", 0),
        ("SÃO-1".as_bytes(), 0),
        (b"v1.2", 0),
        (b"a/b", 1),
        (b"a b", 1),
        (b".", 1),
        (b"", 1),
        ("a\u{a0}b".as_bytes(), 1),
        // An ID that is not UTF-8 is refused.
        (b"a\xffb", 1),
    ];
    for (id, code) in cases {
        let out = bridge_in(
            &[
                os("__bridge"),
                os("prompt"),
                os("jira-id-valid"),
                std::ffi::OsStr::from_bytes(id),
            ],
            dir.path(),
            &[],
        );
        assert_eq!(out.status.code(), Some(code), "{id:?}");
        assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{id:?}");
    }
}

#[test]
fn bridge_prompt_resume_notice_prints_the_notice_and_a_line_break() {
    let dir = tempfile::tempdir().unwrap();
    for (holder, kind) in [
        ("ticket", nick::prompt::Holder::Ticket),
        ("epic", nick::prompt::Holder::Epic),
    ] {
        let old: &[u8] = "SÃO-$1".as_bytes();
        let new: &[u8] = b"N\xff-2";
        let out = bridge_in(
            &[
                os("__bridge"),
                os("prompt"),
                os("resume-notice"),
                std::ffi::OsStr::from_bytes(old),
                std::ffi::OsStr::from_bytes(new),
                os(holder),
            ],
            dir.path(),
            &[],
        );
        assert_eq!(out.status.code(), Some(0), "{holder}");
        assert!(out.stderr.is_empty());
        let mut expected = nick::prompt::resume_id_notice(old, new, kind);
        expected.push(b'\n');
        assert_eq!(out.stdout, expected, "{holder}");
    }
    for args in [
        &["__bridge", "prompt", "resume-notice", "A", "B"][..],
        &["__bridge", "prompt", "resume-notice", "A", "B", "Ticket"],
        &["__bridge", "prompt", "resume-notice", "A", "B", ""],
        &[
            "__bridge",
            "prompt",
            "resume-notice",
            "A",
            "B",
            "ticket",
            "x",
        ],
    ] {
        let args: Vec<&std::ffi::OsStr> = args.iter().map(|a| os(a)).collect();
        let out = bridge_in(&args, dir.path(), &[]);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty());
    }
}

#[test]
fn bridge_prompt_logs_dir_reads_nick_prompt_logs_dir() {
    let dir = tempfile::tempdir().unwrap();
    let args = [os("__bridge"), os("prompt"), os("logs-dir")];
    for ok in ["/tmp/x", "/com espaço/logs/", "/"] {
        let out = bridge_in(&args, dir.path(), &[("NICK_PROMPT_LOGS_DIR", os(ok))]);
        assert_eq!(out.status.code(), Some(0), "{ok}");
        assert_eq!(out.stdout, format!("{ok}\n").into_bytes());
        assert!(out.stderr.is_empty());
    }
    let error = format!("{}\n", nick::prompt::LOGS_DIR_ERROR);
    let unset = bridge_in(&args, dir.path(), &[]);
    let mut outs = vec![unset];
    for bad in ["", "logs", "./logs", "~/logs"] {
        outs.push(bridge_in(
            &args,
            dir.path(),
            &[("NICK_PROMPT_LOGS_DIR", os(bad))],
        ));
    }
    for out in outs {
        assert_eq!(out.status.code(), Some(1));
        assert!(out.stdout.is_empty());
        assert_eq!(String::from_utf8_lossy(&out.stderr), error);
    }
    let extra = bridge_in(
        &[os("__bridge"), os("prompt"), os("logs-dir"), os("x")],
        dir.path(),
        &[],
    );
    assert_eq!(extra.status.code(), Some(2));
}

#[test]
fn bridge_prompt_legacy_plan_warns_on_stderr_from_the_cwd() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("docs/plans")).unwrap();
    std::fs::write(dir.path().join("docs/plans/SC-1_algo.md"), "").unwrap();
    let args = [os("__bridge"), os("prompt"), os("legacy-plan"), os("SC-1")];
    let out = bridge_in(&args, dir.path(), &[]);
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.is_empty());
    assert_eq!(
        out.stderr,
        nick::prompt::legacy_plan_warnings(dir.path(), b"SC-1")
    );
    assert!(!out.stderr.is_empty());
    for args in [
        &["__bridge", "prompt", "legacy-plan"][..],
        &["__bridge", "prompt", "legacy-plan", "a", "b"],
        &["__bridge", "prompt", "jira-id-valid"],
        &["__bridge", "prompt", "jira-id-valid", "a", "b"],
        &["__bridge", "prompt"],
        &["__bridge", "prompt", "outra"],
    ] {
        let args: Vec<&std::ffi::OsStr> = args.iter().map(|a| os(a)).collect();
        let out = bridge_in(&args, dir.path(), &[]);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty());
    }
}

/// Whether the locale `name` exists on this machine (`locale -a`, which writes `utf8` for
/// `UTF-8`).
fn locale_exists(name: &str) -> bool {
    let wanted = name.to_lowercase().replace("utf-8", "utf8");
    Command::new("locale")
        .arg("-a")
        .output()
        .map(|out| {
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .any(|line| line.to_lowercase() == wanted)
        })
        .unwrap_or(false)
}

/// Decision of the analyst in the NS-78 (paridade.md, difference 4): the warnings of
/// `legacy-plan` follow the collation of the locale of the environment, as the glob of bash
/// did; in C and C.UTF-8 that is the order of the bytes.
#[test]
fn bridge_prompt_legacy_plan_follows_the_collation_of_the_locale() {
    let dir = tempfile::tempdir().unwrap();
    let plans = dir.path().join("docs/plans");
    std::fs::create_dir_all(&plans).unwrap();
    let names = [
        "SC-1_b.md",
        "SC-1_B.md",
        "SC-1_a.md",
        "SC-1_A.md",
        "SC-1_á.md",
        "SC-1_Á.md",
        "SC-1_z.md",
        "SC-1_.md",
        "SC-1_ação.md",
        "SC-1_acao.md",
    ];
    for name in names {
        std::fs::write(plans.join(name), "").unwrap();
    }
    let order = |locale: &str| -> Vec<String> {
        let out = bridge_in(
            &[os("__bridge"), os("prompt"), os("legacy-plan"), os("SC-1")],
            dir.path(),
            &[("LC_ALL", os(locale))],
        );
        assert_eq!(out.status.code(), Some(0));
        String::from_utf8(out.stderr)
            .unwrap()
            .lines()
            .map(|line| {
                let start = line.find("docs/plans/").unwrap() + "docs/plans/".len();
                let end = line.find(" — ").unwrap();
                line[start..end].to_string()
            })
            .collect()
    };
    let mut bytes: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    bytes.sort();
    assert_eq!(order("C"), bytes);
    if locale_exists("C.UTF-8") {
        assert_eq!(order("C.UTF-8"), bytes);
    }
    if locale_exists("pt_BR.UTF-8") {
        // The order the glob of bash gave in pt_BR.UTF-8 (the parity of the NS-78,
        // .nick/docs/NS-78/paridade.md).
        assert_eq!(
            order("pt_BR.UTF-8"),
            [
                "SC-1_acao.md",
                "SC-1_ação.md",
                "SC-1_a.md",
                "SC-1_A.md",
                "SC-1_á.md",
                "SC-1_Á.md",
                "SC-1_b.md",
                "SC-1_B.md",
                "SC-1_.md",
                "SC-1_z.md",
            ]
        );
    } else {
        eprintln!("PULADO: o locale pt_BR.UTF-8 não existe nesta máquina");
    }
}

/// Runs the bridge with `args` and the stdout on /dev/full (every write fails with ENOSPC, as a
/// full disk under the dir of the logs would).
fn bridge_to_full(
    args: &[&std::ffi::OsStr],
    env: &[(&str, &std::ffi::OsStr)],
) -> std::process::Output {
    let dir = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_nick"));
    command
        .args(args)
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path().join("home"))
        .env("XDG_STATE_HOME", dir.path().join("state"))
        .stdout(
            std::fs::File::options()
                .write(true)
                .open("/dev/full")
                .unwrap(),
        )
        .stderr(std::process::Stdio::piped());
    for (key, value) in env {
        command.env(key, value);
    }
    command.output().unwrap()
}

/// NS-78 (review, item 1): an output that can't be written is an error, never a silent 0, so the
/// launcher (`... > "$log_file" || exit 1`) never opens an agent with an empty or cut prompt, as
/// envsubst did ("erro de escrita", exit 1). The same for the other operations with stdout.
#[test]
fn a_bridge_output_that_cant_be_written_exits_with_1_and_the_error() {
    let render = render_args("development", &[b"x"; 12]);
    let resume: Vec<&std::ffi::OsStr> = [
        "__bridge",
        "prompt",
        "resume-notice",
        "NS-1",
        "NS-9",
        "ticket",
    ]
    .iter()
    .map(std::ffi::OsStr::new)
    .collect();
    let logs: Vec<&std::ffi::OsStr> = ["__bridge", "prompt", "logs-dir"]
        .iter()
        .map(std::ffi::OsStr::new)
        .collect();
    let logs_env = [("NICK_PROMPT_LOGS_DIR", std::ffi::OsStr::new("/tmp/logs"))];
    for (label, args, env) in [
        ("render", refs(&render), &[][..]),
        ("resume-notice", resume, &[][..]),
        ("logs-dir", logs, &logs_env[..]),
    ] {
        let out = bridge_to_full(&args, env);
        assert_eq!(out.status.code(), Some(1), "{label}");
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(
            err.starts_with("Erro: não consegui escrever a saída: ") && err.ends_with(".\n"),
            "{label}: {err:?}"
        );
        assert_eq!(err.lines().count(), 1, "{label}: {err:?}");
    }
}

// ---- the piece `claude` of the bridge (NS-79): settings, permission-notice, conversation-file,
// conversation-latest, conversation-cwd ----

/// `__bridge claude <args>` with the cwd at a temporary dir.
fn bridge_claude(args: &[&std::ffi::OsStr]) -> std::process::Output {
    let dir = tempfile::tempdir().unwrap();
    let mut full = vec![os("__bridge"), os("claude")];
    full.extend_from_slice(args);
    bridge_in(&full, dir.path(), &[])
}

#[test]
fn bridge_claude_settings_prints_the_rules_file_as_it_is() {
    let out = bridge_claude(&[os("settings")]);
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stderr.is_empty());
    let file = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/claude/permissions.json"),
    )
    .unwrap();
    assert_eq!(out.stdout, file);
}

#[test]
fn bridge_claude_permission_notice_prints_the_captured_notice() {
    let out = bridge_claude(&[os("permission-notice")]);
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stderr.is_empty());
    let fixture = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../bin/tests/fixtures/argv/aviso_permissao.txt"),
    )
    .unwrap();
    assert_eq!(out.stdout, fixture);
}

#[test]
fn bridge_claude_conversation_file_prints_the_path_and_a_line_break() {
    let out = bridge_claude(&[
        os("conversation-file"),
        std::ffi::OsStr::from_bytes(b"/cfg\xff/"),
        os("/home/u/meu_proj.v2/a b é"),
        os("0f8e-11"),
    ]);
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stderr.is_empty());
    assert_eq!(
        out.stdout,
        b"/cfg\xff//projects/-home-u-meu-proj-v2-a-b--/0f8e-11.jsonl\n"
    );
}

#[test]
fn bridge_claude_conversation_latest_follows_the_chain() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("cfg/projects/-proj");
    std::fs::create_dir_all(&folder).unwrap();
    let a = "0000000a-0000-4000-8000-00000000000a";
    let b = "0000000b-0000-4000-8000-00000000000b";
    std::fs::write(
        folder.join(format!("{a}.jsonl")),
        format!(
            "{{\"type\":\"continued-in\",\"sessionId\":\"{a}\",\"continuedInSessionId\":\"{b}\"}}\n"
        ),
    )
    .unwrap();
    std::fs::write(folder.join(format!("{b}.jsonl")), "{}\n").unwrap();
    let cfg = dir.path().join("cfg");
    for (session, expected) in [(a, b), (b, b), ("nao-existe", "nao-existe")] {
        let out = bridge_claude(&[
            os("conversation-latest"),
            cfg.as_os_str(),
            os("/proj"),
            os(session),
        ]);
        assert_eq!(out.status.code(), Some(0), "{session}");
        assert!(out.stderr.is_empty(), "{session}");
        assert_eq!(out.stdout, format!("{expected}\n").as_bytes(), "{session}");
    }
}

#[test]
fn bridge_claude_conversation_cwd_prints_the_cwd_or_an_empty_line() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("c.jsonl");
    std::fs::write(&file, b"{\"x\":1}\n{\"cwd\":\"/home/u/\xc3\xa9 x\"}\n").unwrap();
    let out = bridge_claude(&[os("conversation-cwd"), file.as_os_str()]);
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stderr.is_empty());
    assert_eq!(out.stdout, b"/home/u/\xc3\xa9 x\n");
    for unknown in [
        dir.path().join("nao existe.jsonl"),
        dir.path().to_path_buf(),
    ] {
        let out = bridge_claude(&[os("conversation-cwd"), unknown.as_os_str()]);
        assert_eq!(out.status.code(), Some(0), "{unknown:?}");
        assert!(out.stderr.is_empty(), "{unknown:?}");
        assert_eq!(out.stdout, b"\n", "{unknown:?}");
    }
}

#[test]
fn a_wrong_use_of_the_claude_piece_exits_with_2() {
    for args in [
        &[][..],
        &["settings", "x"],
        &["permission-notice", "x"],
        &["conversation-file", "/c", "/d"],
        &["conversation-file", "/c", "/d", "s", "x"],
        &["conversation-latest", "/c", "/d"],
        &["conversation-latest", "/c", "/d", "s", "x"],
        &["conversation-cwd"],
        &["conversation-cwd", "/a", "/b"],
        &["other"],
        &["Settings"],
    ] {
        let args: Vec<&std::ffi::OsStr> = args.iter().map(|a| os(a)).collect();
        let out = bridge_claude(&args);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.starts_with("Erro: uso interno do nick: ") && stderr.contains("__bridge claude"),
            "{args:?}: {stderr}"
        );
        assert_eq!(stderr.lines().count(), 1, "{stderr}");
    }
}

/// An output of the piece `claude` that can't be written is an error, never a silent 0: the
/// launcher (`$(...) || exit 1`) never opens claude without the rules or the notice.
#[test]
fn a_claude_output_that_cant_be_written_exits_with_1_and_the_error() {
    for args in [
        &["settings"][..],
        &["permission-notice"],
        &["conversation-file", "/c", "/d", "s"],
        &["conversation-latest", "/c", "/d", "s"],
        &["conversation-cwd", "/nao/existe"],
    ] {
        let mut full = vec![os("__bridge"), os("claude")];
        full.extend(args.iter().map(|a| os(a)));
        let out = bridge_to_full(&full, &[]);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(
            err.starts_with("Erro: não consegui escrever a saída: ") && err.ends_with(".\n"),
            "{args:?}: {err:?}"
        );
        assert_eq!(err.lines().count(), 1, "{args:?}: {err:?}");
    }
}

// ---- the piece `jail` of the bridge (NS-80): mcp-hosts, check, status, notice, options,
// requirements ----

/// `__bridge jail <args>` with the cwd at a temporary dir and `env` added to the clean
/// environment.
fn bridge_jail(
    args: &[&std::ffi::OsStr],
    env: &[(&str, &std::ffi::OsStr)],
) -> std::process::Output {
    let dir = tempfile::tempdir().unwrap();
    let mut full = vec![os("__bridge"), os("jail")];
    full.extend_from_slice(args);
    bridge_in(&full, dir.path(), env)
}

/// A fake ai-jail in `dir`, written by a child sh (a file open for writing in this process could
/// be inherited by a concurrent fork and make running it fail with ETXTBSY): `--version` prints
/// `ai-jail 3.2.0`, the check runs `body`.
fn fake_jail_in(dir: &std::path::Path, body: &str) {
    use std::io::Write;
    std::fs::create_dir_all(dir).unwrap();
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'ai-jail 3.2.0'; exit 0; fi\n{body}\n"
    );
    let mut child = Command::new("/bin/sh")
        .args([
            "-c",
            "cat > \"$1.new\" && chmod 755 \"$1.new\" && mv -f \"$1.new\" \"$1\"",
            "sh",
        ])
        .arg(dir.join("ai-jail"))
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(script.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
}

#[test]
fn bridge_jail_mcp_hosts_prints_the_hosts_and_a_line_break() {
    for (jira, sentry) in [
        ("true", "true"),
        ("true", ""),
        ("false", "true"),
        ("", ""),
        ("TRUE", "x"),
    ] {
        let out = bridge_jail(&[os("mcp-hosts"), os(jira), os(sentry)], &[]);
        assert_eq!(out.status.code(), Some(0));
        assert!(out.stderr.is_empty());
        let mut expected = nick::jail::mcp_hosts(jira.as_bytes(), sentry.as_bytes());
        expected.push(b'\n');
        assert_eq!(out.stdout, expected, "{jira} {sentry}");
    }
}

#[test]
fn bridge_jail_check_prints_the_landlock_state_or_the_error() {
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("bin");
    fake_jail_in(&bin, "echo '▸ Landlock: partially enforced' >&2");
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let env = [("PATH", bin.as_os_str()), ("HOME", home.as_os_str())];
    let check = |enabled: &str, clipboard: &[u8], ports: &str| {
        bridge_jail(
            &[
                os("check"),
                os(enabled),
                std::ffi::OsStr::from_bytes(clipboard),
                os("x.io"),
                os(ports),
                os("/p/.nick/nick.conf"),
                os("true"),
            ],
            &env,
        )
    };
    // Off: nothing at all (not even a look at the values).
    let out = check("false", b"xyz", "abc");
    assert_eq!(
        (out.status.code(), out.stdout.len(), out.stderr.len()),
        (Some(0), 0, 0)
    );
    let out = check("true", b"brando", "54320");
    assert_eq!(out.status.code(), Some(0));
    assert!(
        out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.stdout, "parcial\n".as_bytes());
    // An error: on stderr, nothing on stdout, exit 1; arguments that are not UTF-8 pass as bytes.
    for (clipboard, ports) in [(b"xyz".as_slice(), ""), (b"medio", "0"), (b"m\xffx", "")] {
        let out = check("true", clipboard, ports);
        assert_eq!(out.status.code(), Some(1));
        assert!(out.stdout.is_empty());
        assert!(
            out.stderr.starts_with(b"Erro: JAIL_"),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let out = check("true", b"m\xffx", "");
    assert!(
        out.stderr
            .starts_with(b"Erro: JAIL_CLIPBOARD=\"m\xffx\" em /p/.nick/nick.conf")
    );
    // ai-jail fails: the error ends with the requirements of the machine.
    fake_jail_in(&bin, "echo 'bwrap: falhou' >&2; exit 1");
    let out = check("true", b"", "");
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(
        err.contains("  Saída do ai-jail:\n    bwrap: falhou\n"),
        "{err}"
    );
    let probe = nick::jail::Probe {
        path: Some(bin.clone().into_os_string()),
        os_release: "/etc/os-release".into(),
    };
    assert!(
        err.ends_with(&String::from_utf8(probe.requirements()).unwrap()),
        "{err}"
    );
}

#[test]
fn bridge_jail_status_is_red_only_in_a_terminal_without_no_color() {
    let out = bridge_jail(
        &[os("status"), os("true"), os("brando"), os("completo")],
        &[],
    );
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "⚠️ Jail (ai-jail): ativa | Landlock: completo | modo de clipboard brando\n"
    );
    let out = bridge_jail(&[os("status"), os("false"), os("brando"), os("")], &[]);
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "Jail (ai-jail): desligada — o agente roda direto no seu shell.\n"
    );
    // In a pseudo-terminal (script): red, but not with NO_COLOR set and not empty.
    let in_tty = |no_color: Option<&str>| {
        let mut command = Command::new("script");
        command
            .args(["-qec"])
            .arg(format!(
                "{} __bridge jail status true brando ''",
                env!("CARGO_BIN_EXE_nick")
            ))
            .arg("/dev/null")
            .env_remove("NO_COLOR");
        if let Some(value) = no_color {
            command.env("NO_COLOR", value);
        }
        String::from_utf8(command.output().unwrap().stdout).unwrap()
    };
    assert!(
        in_tty(None).contains("\x1b[31mmodo de clipboard brando\x1b[0m"),
        "{:?}",
        in_tty(None)
    );
    assert!(in_tty(Some("")).contains("\x1b[31m"));
    assert!(
        !in_tty(Some("1")).contains("\x1b["),
        "{:?}",
        in_tty(Some("1"))
    );
}

#[test]
fn bridge_jail_notice_and_options_read_the_home_of_the_environment() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("um\nhome");
    std::fs::create_dir_all(home.join(".pyenv")).unwrap();
    std::fs::create_dir_all(home.join(".cache/ms-playwright")).unwrap();
    let env = nick::jail::Env {
        home: Some(home.clone().into_os_string()),
        playwright_browsers_path: None,
        tmpdir: None,
    };
    let vars = [("HOME", home.as_os_str())];
    let out = bridge_jail(&[os("notice"), os("x.io"), os("1 2")], &vars);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, nick::jail::agent_notice(b"x.io", b"1 2", &env));
    // Each option followed by a NUL (B2): the home with a line break stays one argument.
    let out = bridge_jail(&[os("options"), os("brando"), os("x.io"), os("1")], &vars);
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stderr.is_empty());
    let mut expected = Vec::new();
    for option in nick::jail::options(b"brando", b"x.io", b"1", &env) {
        expected.extend_from_slice(option.as_bytes());
        expected.push(0);
    }
    assert_eq!(out.stdout, expected);
    assert!(out.stdout.starts_with(b"--no-save-config\0"));
    let browsers = tmp.path().join("navegadores");
    std::fs::create_dir_all(&browsers).unwrap();
    let out = bridge_jail(
        &[os("options"), os(""), os(""), os("")],
        &[
            ("HOME", home.as_os_str()),
            ("PLAYWRIGHT_BROWSERS_PATH", browsers.as_os_str()),
        ],
    );
    let env = nick::jail::Env {
        playwright_browsers_path: Some(browsers.into_os_string()),
        ..env
    };
    let expected: Vec<u8> = nick::jail::options(b"", b"", b"", &env)
        .iter()
        .flat_map(|option| [option.as_bytes(), b"\0"].concat())
        .collect();
    assert_eq!(out.stdout, expected);
}

#[test]
fn bridge_jail_requirements_look_at_the_path_of_the_environment() {
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("bin");
    fake_jail_in(&bin, "exit 0");
    for path in [Some(bin.as_os_str()), Some(tmp.path().as_os_str()), None] {
        let vars: Vec<(&str, &std::ffi::OsStr)> = path.map(|p| ("PATH", p)).into_iter().collect();
        let out = bridge_jail(&[os("requirements")], &vars);
        assert_eq!(out.status.code(), Some(0));
        assert!(out.stderr.is_empty());
        let probe = nick::jail::Probe {
            path: path.map(|p| p.to_owned()),
            os_release: "/etc/os-release".into(),
        };
        assert_eq!(
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(probe.requirements()).unwrap()
        );
    }
}

#[test]
fn a_wrong_use_of_the_jail_piece_exits_with_2() {
    for args in [
        &[][..],
        &["mcp-hosts", "true"],
        &["mcp-hosts", "true", "true", "x"],
        &["check", "true", "", "", "", "/c"],
        &["check", "true", "", "", "", "/c", "false", "x"],
        &["status", "true", ""],
        &["status", "true", "", "", "x"],
        &["notice", "x"],
        &["notice", "x", "y", "z"],
        &["options", "", ""],
        &["options", "", "", "", ""],
        &["requirements", "x"],
        &["other"],
        &["Options"],
    ] {
        let args: Vec<&std::ffi::OsStr> = args.iter().map(|a| os(a)).collect();
        let out = bridge_jail(&args, &[]);
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.starts_with("Erro: uso interno do nick: ") && stderr.contains("__bridge jail"),
            "{args:?}: {stderr}"
        );
        assert_eq!(stderr.lines().count(), 1, "{stderr}");
    }
}

/// An output of the piece `jail` that can't be written is an error, never a silent 0: the
/// launcher never opens ai-jail with options cut, nor goes on after a check it couldn't see.
#[test]
fn a_jail_output_that_cant_be_written_exits_with_1_and_the_error() {
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("bin");
    fake_jail_in(&bin, "exit 0");
    for args in [
        &["mcp-hosts", "true", "true"][..],
        &["check", "true", "", "", "", "/c", "false"],
        &["status", "true", "", ""],
        &["notice", "", ""],
        &["options", "", "", ""],
        &["requirements"],
    ] {
        let mut full = vec![os("__bridge"), os("jail")];
        full.extend(args.iter().map(|a| os(a)));
        let out = bridge_to_full(&full, &[("PATH", bin.as_os_str())]);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(
            err.starts_with("Erro: não consegui escrever a saída: ") && err.ends_with(".\n"),
            "{args:?}: {err:?}"
        );
        assert_eq!(err.lines().count(), 1, "{args:?}: {err:?}");
    }
}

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

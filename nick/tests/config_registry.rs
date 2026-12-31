//! The skeleton of the config (`nick::config::skeleton`) read by the reader of Rust, and the
//! files captured from the old bin/nick-init (tests/fixtures/config/). Until the NS-82 (R6) this
//! file was the guard of the two registries of the keys (lib/config/keys.sh × `NICK_KEYS`) and of
//! the two trees of `.nick/` (config_dir_prepare × `docs::prepare_nick_dir`); with the bash gone,
//! the registry is only `NICK_KEYS`, and the parity of the creation, proven then, is recorded in
//! .nick/docs/NS-82/paridade.md.

use std::path::Path;

// ---- NS-81: what bash wrote, the reader of Rust reads (the cases of the old
// lib/tests/test_keys.sh and bin/tests/test_nick_init.sh that read through the bridge; since the
// NS-82 the skeleton is the one of Rust, equal to the files captured from the bash) ----

/// The skeleton of the config (NS-82: the one of Rust, `nick::config::skeleton`, which replaced
/// the `config_print_skeleton nick` of bash; equal to the files the bash wrote, the fixtures).
fn skeleton() -> String {
    nick::config::skeleton(&[])
}

/// What the reader of Rust gives for `text` (the file named `/x/nick.conf` in the warnings): the
/// value of each key (`None` when it got none) and the warnings.
fn read(text: &str) -> (Vec<(&'static str, Option<String>)>, String) {
    let loaded = nick::config::load(b"/x/nick.conf", text.as_bytes());
    let values = nick::config::NICK_KEYS
        .iter()
        .map(|key| {
            let value = loaded
                .values
                .iter()
                .find(|(name, _)| *name == key.name)
                .map(|(_, value)| String::from_utf8(value.clone()).unwrap());
            (key.name, value)
        })
        .collect();
    (values, String::from_utf8(loaded.warnings).unwrap())
}

/// The lines `KEY=...` of the skeleton, in order.
fn assignments(skeleton: &str) -> Vec<&str> {
    skeleton
        .lines()
        .filter(|line| {
            line.split_once('=').is_some_and(|(key, _)| {
                !key.is_empty() && key.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')
            })
        })
        .collect()
}

/// The skeleton is read with no warning (not even by the comments that cite
/// `KEY="value"`), each key with its default, and assigns exactly the keys of the registry, in
/// its order (test_keys.sh, "esqueleto ... lido pela ponte").
#[test]
fn the_skeleton_is_read_with_no_warning() {
    let skeleton = skeleton();
    let (values, warnings) = read(&skeleton);
    assert_eq!(warnings, "");
    for (key, value) in values {
        let default = nick::config::NICK_KEYS
            .iter()
            .find(|k| k.name == key)
            .unwrap()
            .default;
        assert_eq!(value.as_deref(), Some(default), "{key}");
    }
    let keys: Vec<&str> = assignments(&skeleton)
        .iter()
        .map(|line| line.split_once('=').unwrap().0)
        .collect();
    let registry: Vec<&str> = nick::config::NICK_KEYS.iter().map(|k| k.name).collect();
    assert_eq!(keys, registry);
    // The skeleton has the defaults the bash tests asserted.
    assert!(skeleton.contains("\nTDD_ENABLED=\"true\"\n"));
    assert!(skeleton.contains("\nJAIL_ENABLED=\"false\"\n"));
    assert!(skeleton.contains("\nREVIEW_CHECKS_VENV_ENABLED=\"true\"\n"));
    assert!(skeleton.contains("\nREVIEW_CHECKS_SIGNALS=\"\"\n"));
    assert!(skeleton.ends_with("CONTEXT_LIMIT=\"\"\n"));
}

/// Every toggle key of the skeleton (`"true"`/`"false"`) is checked by the reader, and no text
/// key (`""`) is: `"sim"` in place of the value gives exactly one warning of invalid value in the
/// first, none in the second. Every line of the skeleton is one or the other.
#[test]
fn each_key_of_the_skeleton_is_a_toggle_or_a_text() {
    let skeleton = skeleton();
    let (mut toggles, mut texts) = (0, 0);
    for line in assignments(&skeleton) {
        let (key, value) = line.split_once('=').unwrap();
        let changed = skeleton.replace(&format!("\n{line}\n"), &format!("\n{key}=\"sim\"\n"));
        assert_ne!(changed, skeleton, "{line}");
        let (_, warnings) = read(&changed);
        match value {
            "\"true\"" | "\"false\"" => {
                toggles += 1;
                assert_eq!(warnings.matches("Aviso:").count(), 1, "{line}: {warnings}");
                assert!(
                    warnings.contains(&format!("valor \"sim\" inválido para {key}")),
                    "{line}: {warnings}"
                );
            }
            "\"\"" => {
                texts += 1;
                assert_eq!(warnings, "", "{line}");
            }
            other => panic!("{key}: neither a toggle nor a text ({other})"),
        }
    }
    assert!(toggles > 0 && texts > 0, "{toggles} {texts}");
}

/// The missing-key warning of an empty file suggests each line of the skeleton, as it is, in the
/// order of the registry; the block, pasted in a file, is read with no warning and the defaults.
#[test]
fn the_block_of_the_missing_key_warning_is_the_skeleton() {
    let skeleton = skeleton();
    let (_, warnings) = read("");
    let suggested: Vec<&str> = warnings
        .lines()
        .filter_map(|line| line.strip_prefix("  "))
        .filter(|line| !line.starts_with('#'))
        .collect();
    assert_eq!(suggested, assignments(&skeleton));
    let pasted: String = warnings.split_once('\n').unwrap().1.to_string();
    let (values, warnings) = read(&pasted);
    assert_eq!(warnings, "", "{pasted}");
    assert!(
        values.iter().all(|(_, value)| value.is_some()),
        "{values:?}"
    );
    // A file with every key empty is read with no warning too.
    let blank: String = nick::config::NICK_KEYS
        .iter()
        .map(|key| format!("{}=\"\"\n", key.name))
        .collect();
    assert_eq!(read(&blank).1, "");
}

/// The keys of the jail and the JIRA_URL (test_keys.sh): JAIL_ENABLED is a toggle whose invalid
/// value ends in "a opção está desligada."; the three others of the jail are texts, never checked
/// by the reader (the jail checks them), and the JIRA_URL any text, read literally; a missing one
/// is suggested with its default.
#[test]
fn the_keys_of_the_jail_and_the_jira_url_in_the_reader() {
    let without = |key: &str| -> String {
        nick::config::NICK_KEYS
            .iter()
            .filter(|k| k.name != key)
            .map(|k| format!("{}=\"\"\n", k.name))
            .collect()
    };
    let (_, warnings) = read(&format!(
        "{}JAIL_ENABLED=\"sim\"\n",
        without("JAIL_ENABLED")
    ));
    let line = nick::config::NICK_KEYS.len();
    assert_eq!(
        warnings,
        format!(
            "Aviso: /x/nick.conf:{line}: valor \"sim\" inválido para JAIL_ENABLED (valores \
             aceitos: \"true\", \"false\" ou \"\") — a opção está desligada.\n"
        )
    );
    for (key, value) in [
        ("JIRA_URL", "qualquer coisa, sem validar"),
        ("JAIL_CLIPBOARD", "total"),
        ("JAIL_FORWARD_PORTS", "abc"),
        ("JAIL_ALLOW_HOSTS", "https://x"),
    ] {
        let (values, warnings) = read(&format!("{}{key}=\"{value}\"\n", without(key)));
        assert_eq!(warnings, "", "{key}");
        assert!(
            values.contains(&(key_name(key), Some(value.to_string()))),
            "{key}"
        );
    }
    for (key, default) in [
        ("JIRA_URL", ""),
        ("JAIL_ENABLED", "false"),
        ("JAIL_CLIPBOARD", ""),
        ("JAIL_FORWARD_PORTS", ""),
        ("JAIL_ALLOW_HOSTS", ""),
        ("REVIEW_CHECKS", ""),
    ] {
        let (_, warnings) = read(&without(key));
        assert_eq!(
            warnings,
            format!(
                "Aviso: /x/nick.conf não tem todas as chaves da configuração — cada chave \
                 ausente funciona como o valor sugerido abaixo. Adicione ao arquivo:\n  \
                 {key}=\"{default}\"\n"
            ),
            "{key}"
        );
    }
    // NS-109: on by default, so its note says so ("a opção está desligada" would be false).
    let (_, warnings) = read(&without("REVIEW_CHECKS_VENV_ENABLED"));
    assert!(
        warnings.ends_with(
            "  # REVIEW_CHECKS_VENV_ENABLED: a suíte usa a .venv/ ou a venv/ da raiz do projeto. \
             Use \"false\" para rodar sem ela.\n  REVIEW_CHECKS_VENV_ENABLED=\"true\"\n"
        ),
        "{warnings}"
    );
    // The alert keys (NS-103): the note before the line says what empty means.
    for (key, note) in [
        (
            "ALERT_FACTOR",
            "vazio usa o padrão 2: alerta quando o ticket passa de 2× a mediana do histórico.",
        ),
        (
            "ALERT_MIN_TICKETS",
            "vazio usa o padrão 8: só alerta com pelo menos 8 tickets concluídos no histórico.",
        ),
        // NS-94, D7.
        (
            "INSTRUCTIONS_CLEANUP_DAYS",
            "vazio usa o padrão 90: a limpeza das instruções fica pendente 90 dias depois da \
             última.",
        ),
        (
            "INSTRUCTIONS_CLEANUP_GROWTH",
            "vazio usa o padrão 25: a limpeza das instruções fica pendente quando elas crescem \
             25% desde a última.",
        ),
        // NS-96.
        (
            "REVIEW_CHECKS_TIMEOUT",
            "vazio usa o padrão 30: a suíte é interrompida e marcada como travada depois de 30 \
             minutos.",
        ),
        // NS-108.
        (
            "CONTEXT_LIMIT",
            "vazio usa o padrão 100000: acima disso o nick sugere um Desenvolvimento novo ao \
             devolver. 0 desliga a sugestão.",
        ),
    ] {
        let (_, warnings) = read(&without(key));
        assert_eq!(
            warnings,
            format!(
                "Aviso: /x/nick.conf não tem todas as chaves da configuração — cada chave \
                 ausente funciona como o valor sugerido abaixo. Adicione ao arquivo:\n  \
                 # {key}: {note}\n  {key}=\"\"\n"
            ),
            "{key}"
        );
    }
}

/// The `&'static str` of the registry named `key`.
fn key_name(key: &str) -> &'static str {
    nick::config::NICK_KEYS
        .iter()
        .find(|k| k.name == key)
        .unwrap()
        .name
}

/// A file captured from the old bin/nick-init (nick/tests/fixtures/config/, NS-82).
fn fixture(name: &str) -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/config")
            .join(name),
    )
    .unwrap()
}

/// The fixtures are what the skeleton of Rust writes, with the defaults and with the JIRA_URL
/// answered (the oracle of the creation, after the bash).
#[test]
fn the_fixtures_are_the_skeleton_of_rust() {
    assert_eq!(fixture("nick.conf"), nick::config::skeleton(&[]));
    assert_eq!(
        fixture("nick.conf.jira_url"),
        nick::config::skeleton(&[("JIRA_URL", "https://j/browse/")])
    );
}

/// The nick.conf the old bin/nick-init wrote (the fixtures) is read with no warning, with the
/// defaults (test_nick_init.sh), and with the JIRA_URL answered, when one is (NS-53).
#[test]
fn the_config_of_nick_init_is_read_with_no_warning() {
    let (values, warnings) = read(&fixture("nick.conf"));
    assert_eq!(warnings, "");
    let value = |values: &[(&str, Option<String>)], key: &str| {
        values.iter().find(|(k, _)| *k == key).unwrap().1.clone()
    };
    assert_eq!(value(&values, "TDD_ENABLED").as_deref(), Some("true"));
    assert_eq!(value(&values, "JAIL_ENABLED").as_deref(), Some("false"));
    assert_eq!(value(&values, "STACK_DESCRIPTION").as_deref(), Some(""));
    let (values, warnings) = read(&fixture("nick.conf.jira_url"));
    assert_eq!(warnings, "");
    assert_eq!(
        value(&values, "JIRA_URL").as_deref(),
        Some("https://j/browse/")
    );
}

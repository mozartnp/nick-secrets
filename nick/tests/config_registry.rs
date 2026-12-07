//! Guard of the two registries of the config keys (NS-77, until the R6): lib/config/keys.sh,
//! which bin/nick-init still uses for the skeleton (with the comments and the init question),
//! and the registry in Rust (`nick::config::NICK_KEYS`), which reads the config. Both must have
//! the same keys, defaults and notes, in the same order: a key added to one side only fails
//! here. The bash side is read by running it (`config_register_nick_keys`), never by parsing
//! the file.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A file of the repository.
fn repo(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(rel)
}

/// (name, default, note) of each key registered by `keys_sh` (after lib/config/config.sh), in
/// the order of the registry.
fn bash_registry(keys_sh: &Path) -> Vec<(String, String, String)> {
    let out = Command::new("bash")
        .arg("-c")
        .arg(
            "set -euo pipefail; source \"$1\"; source \"$2\"; config_register_nick_keys; \
             for i in \"${!CONFIG_KEYS[@]}\"; do printf '%s\\0%s\\0%s\\0' \
             \"${CONFIG_KEYS[$i]}\" \"${CONFIG_KEY_DEFAULTS[$i]}\" \"${CONFIG_KEY_NOTES[$i]}\"; done",
        )
        .arg("_")
        .arg(repo("lib/config/config.sh"))
        .arg(keys_sh)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .output()
        .expect("run bash");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let fields: Vec<String> = out
        .stdout
        .split(|b| *b == 0)
        .map(|field| String::from_utf8(field.to_vec()).expect("UTF-8"))
        .collect();
    // The output ends with a NUL, so the last field is empty.
    assert_eq!(fields.len() % 3, 1, "{fields:?}");
    fields
        .chunks(3)
        .filter(|chunk| chunk.len() == 3)
        .map(|chunk| (chunk[0].clone(), chunk[1].clone(), chunk[2].clone()))
        .collect()
}

/// The registry in Rust, in the same shape.
fn rust_registry() -> Vec<(String, String, String)> {
    nick::config::NICK_KEYS
        .iter()
        .map(|key| {
            (
                key.name.to_string(),
                key.default.to_string(),
                key.note.to_string(),
            )
        })
        .collect()
}

#[test]
fn keys_sh_and_the_rust_registry_are_the_same() {
    let bash = bash_registry(&repo("lib/config/keys.sh"));
    assert_eq!(bash.len(), 11, "{bash:?}");
    assert_eq!(bash, rust_registry());
}

/// Controls on a copy of keys.sh: a note changed, a default changed and a key added only to the
/// bash side each make the two registries differ.
#[test]
fn a_change_on_one_side_only_is_caught() {
    let original = std::fs::read_to_string(repo("lib/config/keys.sh")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let copy = tmp.path().join("keys.sh");
    let changed_note = original.replacen("mantê-la desligada.", "mantê-la desligada!", 1);
    let changed_default = original.replacen(
        "config_register_key JAIL_ENABLED \"false\"",
        "config_register_key JAIL_ENABLED \"true\"",
        1,
    );
    let added_key = original.replacen(
        "config_register_nick_keys() {\n",
        "config_register_nick_keys() {\n  config_register_key NEW_X_ENABLED \"false\" \"\" 'NEW_X_ENABLED: nova.' || return 1\n",
        1,
    );
    for changed in [changed_note, changed_default, added_key] {
        assert_ne!(changed, original, "the control changed the copy");
        std::fs::write(&copy, &changed).unwrap();
        assert_ne!(bash_registry(&copy), rust_registry());
    }
    // Positive control: the copy unchanged gives the same registry.
    std::fs::write(&copy, &original).unwrap();
    assert_eq!(bash_registry(&copy), rust_registry());
}

/// The names of the tree of the nick in a project, of lib/config/config.sh (`CONFIG_*_NAME`,
/// which bin/nick-init still uses until the R6) and of nick/src/docs.rs (NS-78: the prompt is
/// built by prompt.rs from the second): both must be the same.
#[test]
fn the_names_of_the_tree_are_the_same_in_config_sh_and_docs_rs() {
    let out = Command::new("bash")
        .arg("-c")
        .arg(
            "set -euo pipefail; source \"$1\"; printf '%s\\0%s\\0%s\\0' \
             \"$CONFIG_NICK_DIR_NAME\" \"$CONFIG_EXCHANGE_DIR_NAME\" \"$CONFIG_DOCS_DIR_NAME\"",
        )
        .arg("_")
        .arg(repo("lib/config/config.sh"))
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .output()
        .expect("run bash");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bash: Vec<String> = out
        .stdout
        .split(|b| *b == 0)
        .filter(|field| !field.is_empty())
        .map(|field| String::from_utf8(field.to_vec()).expect("UTF-8"))
        .collect();
    use nick::docs::{DOCS_DIR_NAME, EXCHANGE_DIR_NAME, NICK_DIR_NAME};
    assert_eq!(
        bash,
        [
            NICK_DIR_NAME.to_string(),
            format!("{NICK_DIR_NAME}/{EXCHANGE_DIR_NAME}"),
            format!("{NICK_DIR_NAME}/{DOCS_DIR_NAME}"),
        ]
    );
}

// ---- NS-81 (C1): the .nick/ tree in bash and in Rust, until the R6 ----

/// What a dir holds, recursively: each path relative to it, with its kind and, for a file, its
/// content; a link with its target (never followed).
fn tree(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            let rel = path.strip_prefix(root).unwrap().display().to_string();
            let meta = std::fs::symlink_metadata(&path).unwrap();
            if meta.file_type().is_symlink() {
                let target = std::fs::read_link(&path).unwrap();
                out.push(format!("{rel} -> {}", target.display()));
            } else if meta.is_dir() {
                out.push(format!("{rel}/"));
                walk(root, &path, out);
            } else {
                let content = std::fs::read(&path).unwrap();
                out.push(format!("{rel}: {:?}", String::from_utf8_lossy(&content)));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// One case of the .nick/ tree: how the project starts, and whether `.nick/` is made read-only.
struct TreeCase {
    name: &'static str,
    setup: fn(&Path),
    read_only: bool,
}

fn tree_cases() -> Vec<TreeCase> {
    vec![
        TreeCase {
            name: "vazio",
            setup: |_| {},
            read_only: false,
        },
        TreeCase {
            name: "árvore existente",
            setup: |p| {
                std::fs::create_dir_all(p.join(".nick/troca")).unwrap();
                std::fs::create_dir_all(p.join(".nick/docs/NS-1")).unwrap();
                std::fs::write(p.join(".nick/docs/NS-1/plan.md"), "plano\n").unwrap();
                std::fs::write(p.join(".nick/.gitignore"), "*\n!.gitignore\n!nick.conf\n").unwrap();
                std::fs::write(p.join(".nick/nick.conf"), "JAIL_ENABLED=\"false\"\n").unwrap();
            },
            read_only: false,
        },
        TreeCase {
            name: ".gitignore editado",
            setup: |p| {
                std::fs::create_dir_all(p.join(".nick")).unwrap();
                std::fs::write(p.join(".nick/.gitignore"), "editado\n").unwrap();
            },
            read_only: false,
        },
        TreeCase {
            name: "troca é um arquivo",
            setup: |p| {
                std::fs::create_dir_all(p.join(".nick")).unwrap();
                std::fs::write(p.join(".nick/troca"), "arquivo").unwrap();
            },
            read_only: false,
        },
        TreeCase {
            name: ".nick é um arquivo",
            setup: |p| std::fs::write(p.join(".nick"), "arquivo").unwrap(),
            read_only: false,
        },
        TreeCase {
            name: ".gitignore é um link quebrado",
            setup: |p| {
                std::fs::create_dir_all(p.join(".nick")).unwrap();
                std::os::unix::fs::symlink("alvo", p.join(".nick/.gitignore")).unwrap();
            },
            read_only: false,
        },
        TreeCase {
            name: ".nick somente leitura",
            setup: |p| std::fs::create_dir_all(p.join(".nick")).unwrap(),
            read_only: true,
        },
        TreeCase {
            name: ".nick somente leitura, sem o .gitignore",
            setup: |p| {
                std::fs::create_dir_all(p.join(".nick/troca")).unwrap();
                std::fs::create_dir_all(p.join(".nick/docs")).unwrap();
            },
            read_only: true,
        },
    ]
}

/// A fresh, physical project dir for `case` (the `$PWD` of bash is then the same path).
fn tree_project(root: &Path, side: &str, case: &TreeCase) -> PathBuf {
    let dir = root.join(format!("{side}-{}", case.name.replace(' ', "_")));
    std::fs::create_dir_all(&dir).unwrap();
    (case.setup)(&dir);
    if case.read_only {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.join(".nick"), std::fs::Permissions::from_mode(0o555))
            .unwrap();
    }
    dir
}

/// Gives `.nick/` back its write bit, so the temporary dir can be removed.
fn writable_again(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if dir.join(".nick").is_dir() {
        let _ = std::fs::set_permissions(dir.join(".nick"), std::fs::Permissions::from_mode(0o755));
    }
}

/// `config_dir_prepare` of `config_sh` with the cwd at `dir` and no PWD in the environment (as the
/// nick ran the old bin/nick-agent: the `$PWD` of bash is then the physical path): its result as
/// `Ok`/`Err(stderr)`.
fn bash_prepare(config_sh: &Path, dir: &Path) -> Result<(), String> {
    let out = Command::new("bash")
        .arg("-c")
        .arg("set -euo pipefail; source \"$1\"; config_dir_prepare")
        .arg("_")
        .arg(config_sh)
        .current_dir(dir)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .output()
        .expect("run bash");
    let stderr = String::from_utf8_lossy(&out.stderr).trim_end().to_string();
    match out.status.code() {
        Some(0) => {
            assert_eq!(stderr, "", "a success says nothing");
            Ok(())
        }
        Some(1) => Err(stderr),
        code => panic!("config_dir_prepare: {code:?} {stderr}"),
    }
}

/// Each case run by the bash of `config_sh` and by `docs::prepare_nick_dir`: the differences
/// (result, message or tree), by case.
fn tree_differences(config_sh: &Path) -> Vec<String> {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let mut differences = Vec::new();
    for case in tree_cases() {
        let bash_dir = tree_project(&root, "bash", &case);
        let rust_dir = tree_project(&root, "rust", &case);
        if case.read_only && std::fs::write(bash_dir.join(".nick/probe"), "").is_ok() {
            // As root, a read-only dir is written anyway: the case proves nothing.
            writable_again(&bash_dir);
            writable_again(&rust_dir);
            continue;
        }
        let bash = bash_prepare(config_sh, &bash_dir);
        let rust = nick::docs::prepare_nick_dir(&rust_dir);
        writable_again(&bash_dir);
        writable_again(&rust_dir);
        let swap = |text: String| text.replace(&bash_dir.display().to_string(), "<projeto>");
        let bash = bash.map_err(swap);
        let rust = rust.map_err(|text| text.replace(&rust_dir.display().to_string(), "<projeto>"));
        if bash != rust {
            differences.push(format!("{}: bash {bash:?} × Rust {rust:?}", case.name));
        }
        let (bash_tree, rust_tree) = (tree(&bash_dir), tree(&rust_dir));
        if bash_tree != rust_tree {
            differences.push(format!(
                "{}: a árvore bash {bash_tree:?} × Rust {rust_tree:?}",
                case.name
            ));
        }
    }
    differences
}

#[test]
fn config_dir_prepare_and_the_rust_tree_are_the_same() {
    assert_eq!(
        tree_differences(&repo("lib/config/config.sh")),
        Vec::<String>::new()
    );
}

/// Positive control on a copy of config.sh: one line more in the .gitignore, and the same
/// message with another text, each make the two differ.
#[test]
fn a_change_of_config_dir_prepare_only_is_caught() {
    let original = std::fs::read_to_string(repo("lib/config/config.sh")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let copy = tmp.path().join("config.sh");
    let extra_line = original.replacen("'!.gitignore' ", "'!.gitignore' '!extra' ", 1);
    let other_message = original.replacen("(.gitignore, troca/ e docs/) em $PWD.", "em $PWD!", 1);
    for changed in [extra_line, other_message] {
        assert_ne!(changed, original, "the control changed the copy");
        std::fs::write(&copy, &changed).unwrap();
        assert_ne!(tree_differences(&copy), Vec::<String>::new());
    }
    // The copy unchanged gives no difference.
    std::fs::write(&copy, &original).unwrap();
    assert_eq!(tree_differences(&copy), Vec::<String>::new());
}

// ---- NS-81: what bash writes, the reader of Rust reads (the cases of lib/tests/test_keys.sh
// and bin/tests/test_nick_init.sh that read through the bridge, until the R6) ----

/// The skeleton of the config as bin/nick-init writes it (`config_print_skeleton nick`, of
/// lib/config/config.sh with the keys of lib/config/keys.sh).
fn bash_skeleton() -> String {
    let out = Command::new("bash")
        .arg("-c")
        .arg(
            "set -euo pipefail; source \"$1\"; source \"$2\"; config_register_nick_keys; \
             config_print_skeleton nick",
        )
        .arg("_")
        .arg(repo("lib/config/config.sh"))
        .arg(repo("lib/config/keys.sh"))
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .output()
        .expect("run bash");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("UTF-8")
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

/// The skeleton of bash is read with no warning (not even by the comments that cite
/// `KEY="value"`), each key with its default, and assigns exactly the keys of the registry, in
/// its order (test_keys.sh, "esqueleto ... lido pela ponte").
#[test]
fn the_skeleton_of_bash_is_read_with_no_warning() {
    let skeleton = bash_skeleton();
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
    assert!(skeleton.ends_with("JAIL_ALLOW_HOSTS=\"\"\n"));
}

/// Every toggle key of the skeleton (`"true"`/`"false"`) is checked by the reader, and no text
/// key (`""`) is: `"sim"` in place of the value gives exactly one warning of invalid value in the
/// first, none in the second. Every line of the skeleton is one or the other.
#[test]
fn each_key_of_the_skeleton_is_a_toggle_or_a_text() {
    let skeleton = bash_skeleton();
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
    let skeleton = bash_skeleton();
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
}

/// The `&'static str` of the registry named `key`.
fn key_name(key: &str) -> &'static str {
    nick::config::NICK_KEYS
        .iter()
        .find(|k| k.name == key)
        .unwrap()
        .name
}

/// Runs bin/nick-init (with bash) in a new project, `input` on its stdin; its nick.conf.
fn init_config(input: &str) -> String {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new("bash")
        .arg(repo("bin/nick-init"))
        .current_dir(dir.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("run bin/nick-init");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::read_to_string(dir.path().join(".nick/nick.conf")).unwrap()
}

/// The nick.conf bin/nick-init writes is read with no warning, with the defaults
/// (test_nick_init.sh), and with the JIRA_URL answered, when one is (NS-53).
#[test]
fn the_config_of_nick_init_is_read_with_no_warning() {
    let (values, warnings) = read(&init_config(""));
    assert_eq!(warnings, "");
    let value = |values: &[(&str, Option<String>)], key: &str| {
        values.iter().find(|(k, _)| *k == key).unwrap().1.clone()
    };
    assert_eq!(value(&values, "TDD_ENABLED").as_deref(), Some("true"));
    assert_eq!(value(&values, "JAIL_ENABLED").as_deref(), Some("false"));
    assert_eq!(value(&values, "STACK_DESCRIPTION").as_deref(), Some(""));
    let (values, warnings) = read(&init_config("https://j/browse/\n"));
    assert_eq!(warnings, "");
    assert_eq!(
        value(&values, "JIRA_URL").as_deref(),
        Some("https://j/browse/")
    );
}

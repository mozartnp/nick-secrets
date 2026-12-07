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
/// which bin/nick-agent still uses until the R6) and of nick/src/docs.rs (NS-78: the prompt is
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

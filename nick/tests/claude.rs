//! The Claude Code permission rules embedded in the binary (src/claude/, NS-79, in the place of the
//! old lib/claude/ of bash and its lib/tests/test_claude.sh): the exact format of
//! src/claude/permissions.json, every rule of the policy, no rule in both lists, and the embedded
//! content byte by byte the file on disk. The JSON is checked with serde_json, a dev-dependency
//! only (decision A2 of the plan of the NS-79): it never goes into the binary. The rules live here,
//! out of src/, because no source of src/ may hold a rule (tests/agent.rs).

use std::path::Path;

use nick::claude;
use serde_json::Value;

/// The rules file, read from the disk: the oracle of the embedded content.
fn rules_file() -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/claude/permissions.json"))
        .unwrap()
}

/// The deny rules of the policy (decision 8 of the plan of the NS-21), by the exact string. Test
/// data: the single source of the rules is the permissions.json.
const REQUIRED_DENY: [&str; 20] = [
    // Privilege
    "Bash(sudo *)",
    "Bash(su)",
    "Bash(su *)",
    "Bash(doas *)",
    // Mass destruction
    "Bash(rm -rf *)",
    "Bash(rm -fr *)",
    "Bash(rm -Rf *)",
    "Bash(rm -fR *)",
    "Bash(rm -r -f *)",
    "Bash(rm -f -r *)",
    "Bash(rm --recursive --force *)",
    "Bash(rm --force --recursive *)",
    // Rewriting the remote
    "Bash(git push --force*)",
    "Bash(git push * --force*)",
    "Bash(git push -f*)",
    "Bash(git push * -f)",
    "Bash(git push * -f *)",
    // Secrets out of the project
    "Read(~/.ssh/**)",
    "Read(~/.aws/**)",
    "Read(~/.gnupg/**)",
];

/// The ask rules of the policy, by the exact string.
const REQUIRED_ASK: [&str; 13] = [
    // Versioning
    "Bash(git add *)",
    "Bash(git commit *)",
    "Bash(git commit)",
    "Bash(git push)",
    "Bash(git push *)",
    // Loss of local work
    "Bash(git reset --hard*)",
    "Bash(git reset * --hard*)",
    "Bash(git clean *)",
    "Bash(git checkout -- *)",
    "Bash(git restore *)",
    "Bash(git branch -D *)",
    // Secrets of the project
    "Read(**/.env)",
    "Read(**/.env.*)",
];

/// Whether `text` is exactly {"permissions": {"deny": [...], "ask": [...]}, "disableAgentView":
/// true}, the two lists of strings and no other key (the disableAgentView since the NS-50: it
/// turns off the background sessions of claude). None when it is not JSON.
fn shape_ok(text: &str) -> Option<bool> {
    let value: Value = serde_json::from_str(text).ok()?;
    let Some(root) = value.as_object() else {
        return Some(false);
    };
    let mut keys: Vec<&str> = root.keys().map(String::as_str).collect();
    keys.sort_unstable();
    let Some(permissions) = root.get("permissions").and_then(Value::as_object) else {
        return Some(false);
    };
    let mut lists: Vec<&str> = permissions.keys().map(String::as_str).collect();
    lists.sort_unstable();
    let strings = |list: &str| {
        permissions
            .get(list)
            .and_then(Value::as_array)
            .is_some_and(|rules| rules.iter().all(Value::is_string))
    };
    Some(
        keys == ["disableAgentView", "permissions"]
            && root.get("disableAgentView") == Some(&Value::Bool(true))
            && lists == ["ask", "deny"]
            && strings("deny")
            && strings("ask"),
    )
}

/// The rules of permissions.<list> of `text`.
fn rules(text: &str, list: &str) -> Vec<String> {
    let value: Value = serde_json::from_str(text).unwrap();
    value["permissions"][list]
        .as_array()
        .unwrap()
        .iter()
        .map(|rule| rule.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn the_rules_are_valid_json_with_only_deny_ask_and_disable_agent_view() {
    assert_eq!(
        shape_ok(claude::SETTINGS),
        Some(true),
        "{}",
        claude::SETTINGS
    );
}

/// The checker of the format refuses what it must (control): invalid JSON, an extra key, a rule
/// that is not a string, a missing list and a disableAgentView missing, false or a string.
#[test]
fn the_checker_of_the_format_refuses_a_wrong_shape() {
    assert_eq!(
        shape_ok(r#"{"permissions": {"deny": ["Bash(sudo *)"], "ask": []"#),
        None,
        "truncated JSON"
    );
    assert_eq!(
        shape_ok(r#"{"permissions": {"deny": [], "ask": []}, "disableAgentView": true}"#),
        Some(true),
        "control: the right shape, with empty lists"
    );
    for bad in [
        r#"{"permissions": {"deny": [], "ask": [], "allow": []}, "disableAgentView": true}"#,
        r#"{"permissions": {"deny": [], "ask": []}, "disableAgentView": true, "defaultMode": "auto"}"#,
        r#"{"permissions": {"deny": [1], "ask": []}, "disableAgentView": true}"#,
        r#"{"permissions": {"deny": []}, "disableAgentView": true}"#,
        r#"{"permissions": {"deny": [], "ask": []}}"#,
        r#"{"permissions": {"deny": [], "ask": []}, "disableAgentView": false}"#,
        r#"{"permissions": {"deny": [], "ask": []}, "disableAgentView": "true"}"#,
        r#"[]"#,
    ] {
        assert_eq!(shape_ok(bad), Some(false), "{bad}");
    }
}

#[test]
fn every_rule_of_the_policy_is_there_once() {
    let deny = rules(claude::SETTINGS, "deny");
    let ask = rules(claude::SETTINGS, "ask");
    for rule in REQUIRED_DENY {
        assert_eq!(
            deny.iter().filter(|r| *r == rule).count(),
            1,
            "deny: {rule}"
        );
    }
    for rule in REQUIRED_ASK {
        assert_eq!(ask.iter().filter(|r| *r == rule).count(), 1, "ask: {rule}");
    }
}

/// deny wins over ask: a rule in both would only count in deny, and the one in ask would mislead.
#[test]
fn no_rule_is_both_in_deny_and_in_ask() {
    let deny = rules(claude::SETTINGS, "deny");
    let both: Vec<String> = rules(claude::SETTINGS, "ask")
        .into_iter()
        .filter(|rule| deny.contains(rule))
        .collect();
    assert_eq!(both, Vec::<String>::new());
}

/// The embedded content is the file, byte by byte (the include_str! can't drift from it).
#[test]
fn the_embedded_rules_are_the_bytes_of_the_file() {
    assert_eq!(claude::SETTINGS.as_bytes(), rules_file().as_slice());
}

/// The value of --settings is the content without the final line breaks, as the $(cat) of bash
/// gave it.
#[test]
fn the_settings_argument_has_no_final_line_break() {
    let file = rules_file();
    assert!(
        file.ends_with(b"\n"),
        "control: the file ends with a line break"
    );
    let mut trimmed = file.as_slice();
    while let Some(rest) = trimmed.strip_suffix(b"\n") {
        trimmed = rest;
    }
    assert_eq!(claude::settings_arg().as_bytes(), trimmed);
    assert!(!claude::settings_arg().ends_with('\n'));
    assert!(claude::settings_arg().starts_with('{'));
}

/// The check of the build (decision A1): blank is only the bytes of [[:space:]] of ASCII.
#[test]
fn is_blank_is_only_ascii_whitespace() {
    for blank in [&b""[..], b" \t\n", b"\r\n\x0b\x0c ", b"\n\n"] {
        assert!(claude::is_blank(blank), "{blank:?}");
    }
    for full in [&b"{}"[..], b" x ", b"\n{\n", b"\xc2\xa0", b"\0"] {
        assert!(!claude::is_blank(full), "{full:?}");
    }
    assert!(!claude::is_blank(claude::SETTINGS.as_bytes()));
}

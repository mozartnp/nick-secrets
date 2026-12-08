//! The rules of codex embedded in the binary (src/codex/nick.rules, NS-70) against the single
//! source of the rules, src/claude/permissions.json: every deny rule has a translation with
//! `decision = "forbidden"` and every ask rule one with `decision = "prompt"`, cited literally in
//! the `justification`, or is in an explicit list of exceptions with its reason; every rule of
//! codex cites a rule that exists, of the list of its decision; and the embedded content is the
//! file on disk, byte by byte. The JSON is read with serde_json, a dev-dependency only (as in
//! tests/claude.rs).

use std::path::Path;

use nick::{claude, codex};
use serde_json::Value;

/// The rules of the permissions.json that codex can't translate (spike NS-69, step 4): its
/// execpolicy matches commands, never a path read, and the reading goes through the shell.
const EXCEPTIONS: [(&str, &str); 5] = [
    (
        "Read(~/.ssh/**)",
        "sem regra de leitura por caminho no Codex; com a jail, o home privado não tem o ~/.ssh",
    ),
    (
        "Read(~/.aws/**)",
        "sem regra de leitura por caminho no Codex; com a jail, o home privado não tem o ~/.aws",
    ),
    (
        "Read(~/.gnupg/**)",
        "sem regra de leitura por caminho no Codex; com a jail, o home privado não tem o ~/.gnupg",
    ),
    (
        "Read(**/.env)",
        "sem regra de leitura por caminho no Codex: o .env do projeto é lido sem perguntar",
    ),
    (
        "Read(**/.env.*)",
        "sem regra de leitura por caminho no Codex: o .env.* do projeto é lido sem perguntar",
    ),
];

/// A `prefix_rule` of the rules: its decision and its justification.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    decision: String,
    justification: String,
}

/// The value of `key = "..."` in `block` (no escape in the strings of nick.rules).
fn field(block: &str, key: &str) -> Option<String> {
    let at = block.find(&format!("{key} = \""))? + key.len() + 4;
    let end = block[at..].find('"')?;
    Some(block[at..at + end].to_string())
}

/// The `prefix_rule(...)` of `text`, out of the comments (a `#` line).
fn prefix_rules(text: &str) -> Vec<Rule> {
    let code: String = text
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    code.split("prefix_rule(")
        .skip(1)
        .map(|block| Rule {
            decision: field(block, "decision").expect("a decision"),
            justification: field(block, "justification").expect("a justification"),
        })
        .collect()
}

/// The rules of the permissions.json cited in `justification`: each `Bash(...)`/`Read(...)`, up
/// to the `)` that closes it (a rule has no `)` inside).
fn cited(justification: &str) -> Vec<String> {
    let mut out = Vec::new();
    for kind in ["Bash(", "Read("] {
        for (at, _) in justification.match_indices(kind) {
            if let Some(end) = justification[at..].find(')') {
                out.push(justification[at..=at + end].to_string());
            }
        }
    }
    out
}

/// The rules of permissions.<list>.
fn permissions(list: &str) -> Vec<String> {
    let value: Value = serde_json::from_str(claude::SETTINGS).unwrap();
    value["permissions"][list]
        .as_array()
        .unwrap()
        .iter()
        .map(|rule| rule.as_str().unwrap().to_string())
        .collect()
}

/// What is wrong with `rules` (the text of a rules file) against the permissions.json: a rule of
/// deny or ask with no translation of its decision and not in the exceptions, a rule both
/// translated and excepted, a `prefix_rule` that cites nothing, a rule that does not exist or
/// one of the list of another decision.
fn coverage_violations(rules: &str) -> Vec<String> {
    let rules = prefix_rules(rules);
    let deny = permissions("deny");
    let ask = permissions("ask");
    let mut violations = Vec::new();
    let excepted = |rule: &str| EXCEPTIONS.iter().any(|(excepted, _)| *excepted == rule);
    for (list, decision) in [(&deny, "forbidden"), (&ask, "prompt")] {
        for rule in list {
            let translated = rules
                .iter()
                .any(|r| r.decision == decision && cited(&r.justification).contains(rule));
            match (translated, excepted(rule)) {
                (false, false) => violations.push(format!("no translation of {rule}")),
                (true, true) => violations.push(format!("{rule} translated and excepted")),
                _ => {}
            }
        }
    }
    for rule in &rules {
        let cites = cited(&rule.justification);
        if cites.is_empty() {
            violations.push(format!("cites no rule: {}", rule.justification));
        }
        let list = match rule.decision.as_str() {
            "forbidden" => &deny,
            "prompt" => &ask,
            other => {
                violations.push(format!("unknown decision {other}"));
                continue;
            }
        };
        for cite in cites {
            if !list.contains(&cite) {
                violations.push(format!("{cite} is not a rule of its decision"));
            }
        }
    }
    violations
}

#[test]
fn every_rule_of_deny_and_ask_has_a_translation_or_is_an_exception() {
    assert_eq!(coverage_violations(codex::RULES), Vec::<String>::new());
    // Guards: the rules were read, and the permissions.json has both lists.
    assert_eq!(prefix_rules(codex::RULES).len(), 20);
    assert_eq!(permissions("deny").len(), 20);
    assert_eq!(permissions("ask").len(), 13);
}

/// Each exception is a rule of the permissions.json, with a reason.
#[test]
fn every_exception_is_a_rule_with_a_reason() {
    let all = [permissions("deny"), permissions("ask")].concat();
    for (rule, reason) in EXCEPTIONS {
        assert!(all.iter().any(|r| r == rule), "{rule}");
        assert!(!reason.trim().is_empty(), "{rule}");
    }
}

/// Positive controls: the check sees a rule taken out, a wrong decision, a citation of a rule that
/// does not exist, a rule with no citation and a rule both translated and excepted.
#[test]
fn the_coverage_sees_what_it_forbids() {
    let text = codex::RULES;
    // A prefix_rule taken out (the one of doas): its rule has no translation.
    let doas = text.find("prefix_rule(pattern = [\"doas\"]").unwrap();
    let end = doas + text[doas..].find("\n\n").unwrap();
    let without = format!("{}{}", &text[..doas], &text[end..]);
    assert_eq!(
        coverage_violations(&without),
        ["no translation of Bash(doas *)"]
    );
    // The decision of an ask turned into a deny.
    let wrong = text.replacen(
        "decision = \"prompt\",\n    justification = \"nick: git add",
        "decision = \"forbidden\",\n    justification = \"nick: git add",
        1,
    );
    assert_ne!(wrong, text, "the sample was found");
    let violations = coverage_violations(&wrong);
    assert!(
        violations.contains(&"no translation of Bash(git add *)".to_string()),
        "{violations:?}"
    );
    assert!(
        violations.contains(&"Bash(git add *) is not a rule of its decision".to_string()),
        "{violations:?}"
    );
    // A citation that does not exist, and one that cites nothing.
    let extra = format!(
        "{text}\nprefix_rule(pattern = [\"x\"], decision = \"forbidden\",\n    justification = \"nick: x (Bash(x *))\")\n\
         prefix_rule(pattern = [\"y\"], decision = \"forbidden\",\n    justification = \"nick: y\")\n"
    );
    assert_eq!(
        coverage_violations(&extra),
        [
            "Bash(x *) is not a rule of its decision",
            "cites no rule: nick: y"
        ]
    );
    // An exception translated too.
    let read = format!(
        "{text}\nprefix_rule(pattern = [\"cat\"], decision = \"prompt\",\n    justification = \"nick: (Read(**/.env))\")\n"
    );
    assert_eq!(
        coverage_violations(&read),
        ["Read(**/.env) translated and excepted"]
    );
    // A comment is not a rule.
    assert_eq!(
        prefix_rules("# prefix_rule(decision = \"forbidden\", justification = \"x\")\n"),
        Vec::<Rule>::new()
    );
}

/// The embedded content is the file, byte by byte (the include_str! can't drift from it).
#[test]
fn the_embedded_rules_are_the_bytes_of_the_file() {
    let file =
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/codex/nick.rules")).unwrap();
    assert_eq!(codex::RULES.as_bytes(), file.as_slice());
    assert!(!claude::is_blank(codex::RULES.as_bytes()));
}

/// The rules have no trace of the spike they came from.
#[test]
fn the_rules_are_not_the_ones_of_the_spike() {
    assert!(!codex::RULES.to_lowercase().contains("spike"));
}

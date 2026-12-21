//! The menu of the types of an agent ("Abrir agente", NS-35) driven in the PTY: shared by
//! tests/agent.rs and tests/install.rs (review of the NS-52), so a label of the menu lives in one
//! place.

use super::{DOWN, ENTER, Nick};

/// `g` and the check: true when the menu of the types opened, false on the alert.
pub fn open_menu(nick: &mut Nick) -> bool {
    nick.send("g");
    nick.wait_until("the menu or the alert", || {
        let screen = nick.screen();
        screen.contains("Qual papel você quer acionar?") || screen.contains("Agente não aberto")
    });
    nick.screen().contains("Qual papel você quer acionar?")
}

/// Every label of the menu of the types, the longest first (one is the start of another).
pub const TYPE_LABELS: [(&str, &str, Option<&str>); 9] = [
    (
        "Tech Leader - Criar plano a partir do Jira",
        "Tech Leader",
        Some("Criar plano a partir do Jira"),
    ),
    (
        "PO - Criar ou revisar plano do épico",
        "PO",
        Some("Criar ou revisar plano do épico"),
    ),
    (
        "PO - Criar ticket a partir do Sentry",
        "PO",
        Some("Criar ticket a partir do Sentry"),
    ),
    (
        "PO - Conversar para definir ticket",
        "PO",
        Some("Conversar para definir ticket"),
    ),
    (
        "PO - Criar ticket a partir do Jira",
        "PO",
        Some("Criar ticket a partir do Jira"),
    ),
    (
        "Tech Leader - Criar plano",
        "Tech Leader",
        Some("Criar plano"),
    ),
    ("PO - Criar ticket", "PO", Some("Criar ticket")),
    ("Desenvolvimento", "Desenvolvimento", None),
    ("Review", "Review", None),
];

fn select_line(nick: &mut Nick, target: &str, labels: &[&str]) {
    let selected = |screen: String| {
        labels
            .iter()
            .copied()
            .find(|label| screen.contains(&format!("> {label}")))
    };
    nick.wait_until("a selected line", || selected(nick.screen()).is_some());
    while selected(nick.screen()) != Some(target) {
        let before = selected(nick.screen());
        nick.send(DOWN);
        nick.wait_until("the selection to move", || {
            selected(nick.screen()).is_some_and(|line| Some(line) != before)
        });
    }
    nick.send(ENTER);
}

/// The line of the choice of the session (NS-62) that opens the field of a session to link.
pub const LINK_CHOICE: &str = "Vincular sessão existente";

/// The line of the step Motor (NS-70) of the engine Claude, selected by default.
pub const CLAUDE_CHOICE: &str = "> Claude";

/// On the menu, ↓ until `label` is selected (each ↓ waits for the selection to move), and
/// Enter: the step Motor (NS-70), with `Claude` selected.
pub fn choose_engine(nick: &mut Nick, label: &str) {
    select_type(nick, label);
    nick.wait_for(CLAUDE_CHOICE);
}

/// Confirm the type without assuming which engine is selected next.
pub fn select_type(nick: &mut Nick, label: &str) {
    let &(_, role, short) = TYPE_LABELS
        .iter()
        .find(|(full, ..)| *full == label)
        .expect("known agent type");
    select_line(
        nick,
        role,
        &["PO", "Tech Leader", "Desenvolvimento", "Review"],
    );
    nick.wait_until("types or engine", || {
        let screen = nick.screen();
        screen.contains("Qual tipo de conversa")
            || screen.contains("Qual motor vai rodar o agente?")
    });
    if nick.screen().contains("Qual tipo de conversa") {
        let labels: Vec<_> = TYPE_LABELS
            .iter()
            .filter(|(_, r, _)| *r == role)
            .filter_map(|(_, _, short)| *short)
            .collect();
        select_line(nick, short.expect("type of the role"), &labels);
    }
}

/// `choose_engine` and Enter on `Claude` (NS-70: one Enter more than before): the choice of the
/// session (NS-62), with `Sessão nova` selected.
pub fn choose_session(nick: &mut Nick, label: &str) {
    choose_engine(nick, label);
    nick.send(ENTER);
    nick.wait_for("> Sessão nova");
}

/// `choose_session` and Enter on `Sessão nova` (NS-62: one Enter more than before): the form of
/// `label`. The choice shows `Tipo: <label>` too, so the wait is for the form without it.
pub fn choose_type(nick: &mut Nick, label: &str) {
    choose_session(nick, label);
    nick.send(ENTER);
    nick.wait_until(&format!("the form of {label}"), || {
        let screen = nick.screen();
        screen.contains(&format!("Tipo: {label}")) && !screen.contains(LINK_CHOICE)
    });
}

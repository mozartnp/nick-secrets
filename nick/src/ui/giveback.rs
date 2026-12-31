//! The drawing of the way back to the Development (NS-108): what goes, to whom, the size of its
//! context and the options. Only to read; the keys are in app/giveback.rs.

use super::*;
use crate::app::{GiveBack, Recipient, RecipientState};
use crate::giveback::Refusal;
use crate::usage::CONTEXT_LIMIT_KEY;

/// `298.000`.
fn tokens(number: i64) -> String {
    crate::instructions::thousands(number.unsigned_abs()).replace(' ', ".")
}

/// `Contexto: 298.000 tokens · GRANDE (limite 100.000)`: the state in words, never only in color.
fn context_line(view: &GiveBack, agent: &Recipient) -> String {
    let limit = tokens(view.limit);
    match agent.context {
        None => "Contexto: sem dados".into(),
        Some(size) if view.limit == 0 => format!("Contexto: {} tokens", tokens(size)),
        Some(size) if agent.is_big(view.limit) => {
            format!(
                "Contexto: {} tokens · GRANDE (limite {limit})",
                tokens(size)
            )
        }
        Some(size) => format!("Contexto: {} tokens (limite {limit})", tokens(size)),
    }
}

fn summary(view: &GiveBack, index: usize) -> Vec<String> {
    let Some(content) = view.content(index) else {
        let message = match view.selected(index) {
            Some(agent) if matches!(agent.state, RecipientState::Elsewhere(_)) => {
                "Este agente está aberto em outro nick."
            }
            Some(agent) if agent.pending == Err(Refusal::Unreadable) => {
                "O relatório do Review não pôde ser lido."
            }
            _ => "Este agente já recebeu o último resultado.",
        };
        return vec![message.into()];
    };
    let mut text = vec![format!(
        "O {} volta para correção com:",
        printable(&view.key)
    )];
    if let (Some(_), Some(suite)) = (content.run, &view.suite) {
        text.push(format!("  Suíte: {suite}"));
    }
    if let Some(round) = &content.review {
        let [high, medium, low] = round.severity;
        text.push(format!(
            "  Review: rodada {}, alta {high}, média {medium}, baixa {low}",
            round.number
        ));
    }
    if content.unreadable {
        text.push("  O relatório do Review não pôde ser lido: ele não vai.".into());
    }
    if content.stale_review {
        text.push("  Há um pedido ao Review mais novo que esta rodada.".into());
    }
    if view.agents.is_empty() {
        text.push(format!(
            "O {} não tem agente de Desenvolvimento.",
            printable(&view.key)
        ));
    }
    text
}

fn option_lines(view: &GiveBack, index: usize, selected: usize) -> Vec<Line<'static>> {
    let Some(agent) = view.selected(index) else {
        return vec![choice_line(
            "Abrir um Desenvolvimento novo com a mensagem",
            view.opens_new(selected),
        )];
    };
    let name = printable(&agent.name);
    let (label, state) = match agent.state {
        RecipientState::Live => (format!("Colar no terminal de {name}"), "rodando"),
        RecipientState::Stopped => (format!("Retomar {name} com a mensagem"), "parado"),
        RecipientState::Elsewhere(_) => (name.clone(), "em outro nick"),
    };
    let reason = if matches!(agent.state, RecipientState::Elsewhere(_)) {
        ""
    } else {
        match &agent.pending {
            Ok(_) => "",
            Err(Refusal::Unreadable) => " · não lido",
            Err(Refusal::AlreadyDelivered) => " · já recebeu",
            Err(Refusal::Nothing | Refusal::Approved) => " · nada pendente",
        }
    };
    vec![
        choice_line(
            if agent.can_receive() { label } else { name },
            index == selected,
        ),
        Line::from(format!(
            "    {} · aberto em {} · {state}{reason}",
            agent.engine.label(),
            printable(&crate::usage::short_date(&agent.opened_at))
        )),
        Line::from(format!("    {}", context_line(view, agent))),
    ]
}

/// Expand around the selected option, reserving a row at each hidden end.
fn window(
    options: &[Vec<Line>],
    index: usize,
    width: u16,
    height: u16,
) -> (std::ops::Range<usize>, u16) {
    let mut range = index..index + 1;
    let mut used = wrapped_rows(&options[index], width);
    let required = |rows: u16, start: usize, end: usize| {
        rows.saturating_add(u16::from(start > 0) + u16::from(end < options.len()))
    };
    while range.start > 0 {
        let rows = used.saturating_add(wrapped_rows(&options[range.start - 1], width));
        if required(rows, range.start - 1, range.end) > height {
            break;
        }
        range.start -= 1;
        used = rows;
    }
    while range.end < options.len() {
        let rows = used.saturating_add(wrapped_rows(&options[range.end], width));
        if required(rows, range.start, range.end + 1) > height {
            break;
        }
        range.end += 1;
        used = rows;
    }
    let spare = height.saturating_sub(required(used, range.start, range.end));
    (range, spare)
}

pub(super) fn dialog_lines(
    view: &GiveBack,
    index: usize,
    width: u16,
    height: u16,
) -> Vec<Line<'static>> {
    let mut lines: Vec<_> = summary(view, index).into_iter().map(Line::from).collect();
    let mut notes = Vec::new();
    if view.invalid_limit && !view.agents.is_empty() {
        notes.push(format!("{CONTEXT_LIMIT_KEY} inválido: vale o padrão."));
    }
    if view
        .agents
        .iter()
        .enumerate()
        .any(|(i, a)| i != index && a.state != RecipientState::Stopped)
    {
        notes.push("Há outro Desenvolvimento rodando: eles ficam no mesmo código.".into());
    }
    let footer: Vec<_> = notes
        .iter()
        .flat_map(|note| wrap_words(note, width))
        .map(Line::from)
        .collect();
    let room = height
        .saturating_sub(wrapped_rows(&lines, width))
        .saturating_sub(wrapped_rows(&footer, width));
    let options: Vec<_> = (0..=view.agents.len())
        .map(|i| option_lines(view, i, index))
        .collect();
    let (range, spare) = window(&options, index, width, room);
    if spare > 0 {
        lines.push(Line::default());
    }
    let below = options.len() - range.end;
    if range.start > 0 {
        lines.push(Line::from(format!("↑ mais {}", range.start)));
    }
    lines.extend(
        options
            .into_iter()
            .take(range.end)
            .skip(range.start)
            .flatten(),
    );
    if below > 0 {
        lines.push(Line::from(format!("↓ mais {below}")));
    }
    if spare > 1 && !footer.is_empty() {
        lines.push(Line::default());
    }
    lines.extend(footer);
    lines
}

/// All options carrying the stale round share its number.
pub(super) fn stale_line(view: &GiveBack) -> Line<'static> {
    let number = view.fresh.review.as_ref().map_or(0, |round| round.number);
    Line::from(format!(
        "O último pedido ao Review é mais novo que a rodada {number} gravada: ela pode estar \
         desatualizada. Devolver assim mesmo? (s/N)"
    ))
}

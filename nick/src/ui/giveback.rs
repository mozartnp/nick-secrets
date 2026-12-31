//! The drawing of the way back to the Development (NS-108): what goes, to whom, the size of its
//! context and the options. Only to read; the keys are in app/giveback.rs.

use super::*;
use crate::app::GiveBack;
use crate::usage::CONTEXT_LIMIT_KEY;

/// `298.000`.
fn tokens(number: i64) -> String {
    crate::instructions::thousands(number.unsigned_abs()).replace(' ', ".")
}

/// `Contexto: 298.000 tokens · GRANDE (limite 100.000)`: the state in words, never only in color.
fn context_line(view: &GiveBack, context: Option<i64>) -> String {
    let limit = tokens(view.limit);
    match context {
        None => "Contexto: sem dados".into(),
        Some(size) if view.limit == 0 => format!("Contexto: {} tokens", tokens(size)),
        Some(size) if view.is_big() => {
            format!(
                "Contexto: {} tokens · GRANDE (limite {limit})",
                tokens(size)
            )
        }
        Some(size) => format!("Contexto: {} tokens (limite {limit})", tokens(size)),
    }
}

/// The dialog, with the option `index` selected: what goes is of that option.
pub(super) fn dialog_lines(view: &GiveBack, index: usize) -> Vec<Line<'static>> {
    let content = view.content(index);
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
    text.push(String::new());
    match &view.agent {
        None => text.push(format!(
            "O {} não tem agente de Desenvolvimento.",
            printable(&view.key)
        )),
        Some(agent) => {
            let state = if agent.live { "rodando" } else { "parado" };
            text.push(format!("Agente: {} ({state})", printable(&agent.name)));
            text.push(context_line(view, agent.context));
            if view.invalid_limit {
                text.push(format!("{CONTEXT_LIMIT_KEY} inválido: vale o padrão."));
            }
            if agent.live && view.opens_new(index) {
                text.push("Ele continua aberto: os dois ficam no mesmo código.".into());
            }
        }
    }
    text.push(String::new());
    let mut lines: Vec<Line> = text.into_iter().map(Line::from).collect();
    if let Some(agent) = &view.agent {
        let name = printable(&agent.name);
        let label = if agent.live {
            format!("Colar no terminal de {name}")
        } else {
            format!("Retomar {name} com a mensagem")
        };
        lines.push(choice_line(label, !view.opens_new(index)));
    }
    lines.push(choice_line(
        "Abrir um Desenvolvimento novo com a mensagem",
        view.opens_new(index),
    ));
    lines
}

/// The question of a round older than the last request to the Review, of the option `choice` or,
/// before it, of the agent that exists.
pub(super) fn stale_line(view: &GiveBack, choice: Option<usize>) -> Line<'static> {
    let content = choice.map_or(&view.pending, |index| view.content(index));
    let number = content.review.as_ref().map_or(0, |round| round.number);
    Line::from(format!(
        "O último pedido ao Review é mais novo que a rodada {number} gravada: ela pode estar \
         desatualizada. Devolver assim mesmo? (s/N)"
    ))
}

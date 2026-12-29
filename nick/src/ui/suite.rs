//! The drawing of the suite before a Review (NS-96): the label of its node and the panel, only to
//! read. The state is always in words, never only in a color.

use super::*;
use crate::app::{CheckNode, LiveCheck};
use crate::checks::{self, CheckOutcome, CheckResult, Run, RunOutcome};

/// `suíte rodando 2 de 3`, `suíte falhou (1 de 3) · escolha`, `suíte interrompida`.
pub(super) fn state_text(app: &App, node: &CheckNode) -> String {
    if let Some(live) = app.live_check(node.run.id) {
        return format!("suíte rodando {} de {}", live.position, live.commands.len());
    }
    let label = checks::state_label(node.run.outcome, false);
    match node.run.outcome {
        RunOutcome::Running => format!("suíte {label}"),
        RunOutcome::Failed => {
            let bad = node
                .results
                .iter()
                .filter(|r| r.outcome != CheckOutcome::Passed)
                .count();
            format!("suíte {label} ({bad} de {}) · escolha", node.results.len())
        }
        RunOutcome::Passed | RunOutcome::TimedOut | RunOutcome::Cancelled | RunOutcome::Error => {
            format!("suíte {label} · escolha")
        }
    }
}

fn elapsed(live: &LiveCheck) -> String {
    checks::duration_text(live.started.elapsed())
}

/// Out of the jail: in words, and in red.
fn out_of_jail(text: &'static str) -> Span<'static> {
    Span::styled(text, Style::new().fg(Color::Red))
}

/// The label of the node of a Review that did not open.
pub(super) fn check_spans(app: &App, node: &CheckNode) -> (Vec<Span<'static>>, Style) {
    let mut spans = vec![Span::raw(format!("Review · {}", state_text(app, node)))];
    if let Some(live) = app.live_check(node.run.id) {
        spans.push(Span::raw(format!(" · {}", elapsed(live))));
        spans.push(if live.jail {
            Span::raw(" · na jail")
        } else {
            out_of_jail(" [FORA DA JAIL]")
        });
    }
    (spans, Style::new())
}

/// The state of the suite of an agent, after the label of its node. The mark of the agent is of
/// its own jail: a suite out of the jail has one more, first, so that a narrow tree cuts it last.
pub(super) fn agent_suffix(app: &App, agent: i64) -> Vec<Span<'static>> {
    let Some(node) = app.agent_checks(agent) else {
        return Vec::new();
    };
    let state = state_text(app, node);
    match app.live_check(node.run.id) {
        Some(live) if !live.jail => vec![
            Span::raw(" · suíte "),
            out_of_jail("[FORA DA JAIL]"),
            Span::raw(state.trim_start_matches("suíte").to_string()),
        ],
        Some(_) | None => vec![Span::raw(format!(" · {state}"))],
    }
}

/// The caption on the bottom border of the terminal of a live agent, in the place of the
/// consumption: it never resizes the PTY.
pub(super) fn caption(app: &App, agent: i64) -> Option<Line<'static>> {
    let node = app.agent_checks(agent)?;
    let state = state_text(app, node);
    Some(match app.live_check(node.run.id) {
        Some(live) => {
            let place = if live.jail {
                Span::raw("na jail ")
            } else {
                out_of_jail("FORA DA JAIL ")
            };
            let time = elapsed(live);
            Line::from(vec![Span::raw(format!(" {state} · {time} · ")), place])
        }
        None => Line::from(format!(" {state} ")),
    })
}

/// The last suite of the ticket of `detail`, on its panel.
pub(super) fn ticket_line(app: &App, detail: &TicketDetail) -> Option<Line<'static>> {
    let run = detail.last_check.as_ref()?;
    let live = app.live_check(run.id).is_some();
    Some(Line::from(format!(
        "Suíte: {}",
        checks::run_line(run, live, &detail.ticket.key)
    )))
}

/// The round of an agent, on the panel with its data.
pub(super) fn agent_line(app: &App, node: &CheckNode) -> Line<'static> {
    let live = app.live_check(node.run.id).is_some();
    let key = app
        .ticket(node.run.ticket_id)
        .map_or("?", |t| t.key.as_str());
    Line::from(format!("Suíte: {}", checks::run_line(&node.run, live, key)))
}

/// `text` in rows of `width` columns.
fn rows_of(text: &str, style: Style, width: u16) -> Vec<Line<'static>> {
    wrap_words(text, width)
        .into_iter()
        .map(|row| Line::from(row).style(style))
        .collect()
}

/// The ticket and the agent of a run, one row each: they are read whole on their own nodes.
fn owner_rows(app: &App, node: &CheckNode, width: u16) -> Vec<Line<'static>> {
    let run = &node.run;
    let ticket = app.ticket(run.ticket_id);
    let key = printable(ticket.map_or("?", |ticket| ticket.key.as_str()));
    let title = printable(ticket.map_or("", |ticket| ticket.title.as_str()));
    let mut rows = vec![cut_line(format!("{key}  {title}"), width)];
    if let Some(agent) = run.agent_id.and_then(|id| app.agent_record(id)) {
        let (name, state) = (printable(&agent.name), agent_state(app, agent));
        rows.push(cut_line(format!("Agente: {name} · {state}"), width));
    }
    rows
}

/// `owner` above `state`, without the rows of the owner that do not fit in `room`: the state
/// comes first.
fn head_rows(
    mut owner: Vec<Line<'static>>,
    state: Vec<Line<'static>>,
    room: usize,
) -> Vec<Line<'static>> {
    owner.truncate(room.saturating_sub(state.len()));
    owner.extend(state);
    owner
}

/// `text` in rows of `width`, or in one, cut, when they would be more than `room`.
fn rows_or_cut(text: &str, width: u16, room: usize) -> Vec<Line<'static>> {
    let rows = rows_of(text, Style::new(), width);
    if rows.len() <= room {
        return rows;
    }
    vec![cut_line(text.to_string(), width)]
}

/// The state, the jail and the venv of a suite that runs: `head_rows` keeps them all.
fn live_rows(live: &LiveCheck, width: u16, rows: usize) -> Vec<Line<'static>> {
    let state = format!(
        "Suíte: rodando {} de {} · {} · prazo {}",
        live.position,
        live.commands.len(),
        elapsed(live),
        checks::duration_text(live.timeout)
    );
    let mut lines = rows_or_cut(&state, width, rows / 3);
    let red = Style::new().fg(Color::Red);
    let long = "Jail: FORA DA JAIL, os comandos rodam direto no seu shell";
    let place = rows_of(long, red, width);
    if live.jail {
        lines.push(cut_line("Jail: na jail".into(), width));
    } else if place.len() <= rows / 4 {
        lines.extend(place);
    } else {
        lines.push(cut_line("Jail: FORA DA JAIL".into(), width).style(red));
    }
    let venv = live.venv.map(|venv| format!("Venv: {}", venv.folder()));
    lines.extend(venv.map(|text| cut_line(text, width)));
    lines
}

/// The rows of a result: the command, and the path of the log of one that did not pass.
fn result_rows(app: &App, run: &Run, result: &CheckResult, width: u16) -> Vec<Line<'static>> {
    const INDENT: &str = "   ";
    let mut rows = rows_of(&checks::result_line(result), Style::new(), width);
    if result.outcome != CheckOutcome::Passed && result.logged {
        let key = app.ticket(run.ticket_id).map_or("?", |t| t.key.as_str());
        let path = printable(&docs::check_log_path(key, run.id, result.position));
        let inside = width.saturating_sub(INDENT.len() as u16);
        rows.extend(
            wrap_words(&format!("log: {path}"), inside)
                .into_iter()
                .map(|row| Line::from(format!("{INDENT}{row}"))),
        );
    }
    rows
}

/// The panel of a run in `rows` rows of `width` columns, each `Line` one row. While it runs: the
/// command of now, the end of the output and, above them, the last results that fit; then the
/// `Ended`, from the row `panel_scroll` of the App.
pub(super) fn check_lines(
    app: &App,
    node: &CheckNode,
    width: u16,
    rows: u16,
) -> Vec<Line<'static>> {
    let Some(live) = app.live_check(node.run.id) else {
        return ended(app, node, width, rows).lines(app.panel_scroll, width);
    };
    let rows = usize::from(rows);
    let command = live.commands.get(live.position.saturating_sub(1));
    let command = printable(command.map_or("", String::as_str));
    let now = rows_or_cut(&format!("Rodando agora: {command}"), width, rows / 4);
    // Below the command, a blank row and at least one of output.
    let room = rows.saturating_sub(now.len() + 2);
    let state = live_rows(live, width, rows);
    let mut lines = head_rows(owner_rows(app, node, width), state, room);
    // The results take up to a third of what is left.
    let left = rows.saturating_sub(lines.len() + now.len() + 1);
    lines.extend(last_results(app, node, width, left / 3));
    lines.extend(now);
    lines.push(Line::from(""));
    // The end of the output, cut (never wrapped) to the columns: only what fits.
    let left = rows.saturating_sub(lines.len());
    let output = checks::lock(&live.tail).lines(left);
    lines.extend(
        output
            .into_iter()
            .map(|line| cut_line(line, width).style(Style::new().add_modifier(Modifier::DIM))),
    );
    lines
}

/// The panel of a run that is not running here: `head` and `keys` stay, and `body` scrolls, `page`
/// rows at a time up to `max`. The drawing and the keys use the same one.
struct Ended {
    head: Vec<Line<'static>>,
    body: Vec<Line<'static>>,
    keys: Vec<Line<'static>>,
    page: usize,
    max: usize,
}

fn ended(app: &App, node: &CheckNode, width: u16, rows: u16) -> Ended {
    let rows = usize::from(rows);
    let run = &node.run;
    let key = app.ticket(run.ticket_id).map_or("?", |t| t.key.as_str());
    let text = format!("Suíte: {}", checks::run_line(run, false, key));
    let state = rows_or_cut(&text, width, rows / 3);
    let hint = check_hint(run.outcome, run.agent_id.is_some());
    // A row more than the third of the state in a narrow panel: the keys are whole or useless.
    let mut keys = rows_or_cut(hint, width, rows / 3 + 1);

    let mut body = Vec::new();
    let whole = rows_of(&text, Style::new(), width);
    // A state that was cut is read whole here.
    if whole.len() > state.len() {
        body.extend(whole);
    }
    if let Some(error) = &run.error {
        let text = format!("Erro: {}", printable(error));
        body.extend(rows_of(&text, Style::new(), width));
    }
    if let Some(error) = app.check_open_error(run.id) {
        let text = format!("O Review não abriu: {}", printable(error));
        body.extend(rows_of(&text, Style::new().fg(Color::Red), width));
    }
    let results = node.results.iter();
    body.extend(results.flat_map(|result| result_rows(app, run, result, width)));

    // A row of the body and the one that says where the scroll is; in the smallest panels the
    // keys go (they are on the help too), and then the state is all there is.
    const BODY: usize = 2;
    if state.len() + keys.len() + 1 + BODY > rows {
        keys.clear();
    }
    let below = if keys.is_empty() { 0 } else { keys.len() + 1 };
    let room = rows.saturating_sub(below + BODY);
    let head = head_rows(owner_rows(app, node, width), state, room);
    let room = rows.saturating_sub(head.len() + below);
    let (page, max) = if body.len() <= room {
        (room, 0)
    } else {
        let page = room.saturating_sub(1).max(1);
        (page, body.len() - page)
    };
    Ended {
        head,
        body,
        keys,
        page,
        max,
    }
}

impl Ended {
    fn lines(self, scroll: usize, width: u16) -> Vec<Line<'static>> {
        let start = scroll.min(self.max);
        let total = self.body.len();
        let mut lines = self.head;
        lines.extend(self.body.into_iter().skip(start).take(self.page));
        if self.max > 0 {
            let end = (start + self.page).min(total);
            let first = start + 1;
            // The keys come first: they are nowhere else on the screen, so a cut never takes them.
            let long = format!("PgUp/PgDn rolar · linhas {first}–{end} de {total}");
            let text = if Span::raw(long.as_str()).width() <= usize::from(width) {
                long
            } else {
                format!("PgUp/PgDn {first}–{end}/{total}")
            };
            lines.push(cut_line(text, width));
        }
        if !self.keys.is_empty() {
            lines.push(Line::from(""));
            lines.extend(self.keys);
        }
        lines
    }
}

/// `text` in one row, cut with `…`.
fn cut_line(text: String, width: u16) -> Line<'static> {
    Line::from(marquee::ellipsize(&[Span::raw(text)], usize::from(width)))
}

/// The newest results in at most `room` rows; when some are out, the first row says how many.
pub(super) fn last_results(
    app: &App,
    node: &CheckNode,
    width: u16,
    room: usize,
) -> Vec<Line<'static>> {
    if room == 0 {
        return Vec::new();
    }
    let mut shown: Vec<Vec<Line<'static>>> = Vec::new();
    let mut used = 0;
    for result in node.results.iter().rev() {
        let rows = result_rows(app, &node.run, result, width);
        if used + rows.len() > room {
            break;
        }
        used += rows.len();
        shown.push(rows);
    }
    let mut lines = Vec::new();
    if shown.len() < node.results.len() {
        // The row of the count takes the place of the oldest one, when there is none left.
        if used == room {
            shown.pop();
        }
        let out = node.results.len() - shown.len();
        let count = count_of(out, "resultado anterior", "resultados anteriores");
        lines.push(cut_line(format!("… {count}"), width));
    }
    lines.extend(shown.into_iter().rev().flatten());
    lines
}

/// The window of the results of `node` (`Ended`), for the keys that scroll them; None while it
/// runs: the panel follows the output.
pub(super) fn check_window(
    app: &App,
    node: &CheckNode,
    width: u16,
    rows: u16,
) -> Option<(usize, usize)> {
    if app.live_check(node.run.id).is_some() {
        return None;
    }
    let ended = ended(app, node, width, rows);
    Some((ended.page, ended.max))
}

/// What can be done with a run that is not running here. It cites keys of the tree: the tests of
/// the panel check them against the table. A `round` dropped stays, as cancelled.
pub(super) fn check_hint(outcome: RunOutcome, round: bool) -> &'static str {
    match outcome {
        RunOutcome::Running if round => "r recomeçar a suíte · x descartar · a o agente roda",
        RunOutcome::Running => "r recomeçar a suíte · x excluir · a o agente roda",
        RunOutcome::Passed => "g seguir para o Review · b devolver ao Dev · x descartar",
        RunOutcome::Failed | RunOutcome::TimedOut | RunOutcome::Cancelled | RunOutcome::Error => {
            "g seguir para o Review · b devolver ao Dev · x descartar · a o agente roda"
        }
    }
}

//! Drawing the TUI with ratatui, with no business rule: everything comes from the `App` state
//! (and, with an agent running, from the vt100 screen of the shown agent's terminal, drawn
//! with tui-term). The texts are in PT-BR; every text that comes from the operator or the
//! system goes through `paths::printable` (control characters become `?`). Where each part
//! goes is computed once, by `layout`, which the loop also uses for the size of each PTY and
//! for the mouse (NS-34): two copies of the count would drift apart.

use crate::usage::{compact_usage, metric, short_date};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, List, ListItem, ListState, Paragraph, Wrap};
use tui_term::widget::{Cursor, PseudoTerminal};

use crate::agents::{self, Agent, AgentState, Engine, Holder, Owner};
use crate::app::{
    App, Button, ConfigForm, ConfigMode, Dialog, EpicDetail, Handover, InstructionsButton,
    InstructionsView, NewItem, Row, RunningAgent, Screen, TicketDetail, TicketField,
};
/// `Place` lives in bindings.rs since the NS-59 (the place of a key and of its help).
pub(crate) use crate::bindings::Place;
use crate::bindings::{
    BINDINGS, Binding, Context, Filter, Query, TERMINAL_NOTES, TREE_PLACES, Text,
};
use crate::config;
use crate::db::{Epic, StageChangeRow};
use crate::docs;
use crate::launch::{Precheck, Rendered};
use crate::marquee;
use crate::mascot::{
    self, BUBBLE_COLS, BUBBLE_ROWS, MASCOT_COLS, MASCOT_ROWS, MEOW_TEXT, TREE_MIN_ROWS,
};
use crate::paths::{count_of, printable};
use crate::projects;
use crate::stages::{self, Input, Rule};
use crate::suggestion::{self, Reason};
use crate::tickets::{self, Ticket, TicketStage};
use crate::tree::{NodeId, Visible};
use crate::version;

mod giveback;
mod suite;

/// The widest the list gets beside an agent (NS-34); never more than half the window.
pub const LIST_WIDTH: u16 = 40;

/// The mark of the selected row of the tree. The `List` keeps its width on every row while a
/// row is selected (always, on the tree), so it is out of the room of each row (NS-55, D2).
pub const HIGHLIGHT_SYMBOL: &str = "> ";

/// The icon of the module on the tree (NS-73): one column, in any font; no color (color is
/// state on the nick).
pub const MODULE_ICON: &str = "◆";

/// The icon of a project on the tree (NS-73): one column, in any font; no color.
pub const PROJECT_ICON: &str = "■";

/// The color of the border of the focused panel beside an agent (NS-37).
pub const FOCUS_COLOR: Color = Color::Cyan;

/// The blue of PO and Tech Leader (NS-45): of the 16 colors, and not the cyan of `FOCUS_COLOR`.
pub const STAGE_BLUE: Color = Color::LightBlue;

/// The orange of Dev and Review (NS-45): the 208 of the 256 palette (approximated with 16 colors).
pub const STAGE_ORANGE: Color = Color::Indexed(208);

/// The gray of a rejected ticket (NS-61, D9): the whole label on the tree, and the mark on the
/// panel. The 8 of the 16 colors (`Idx(8)` in the vt100).
pub const STAGE_GRAY: Color = Color::DarkGray;

/// The color of the ID and of the title of an epic on the tree (NS-45).
pub const EPIC_COLOR: Color = Color::Magenta;

/// The color of each stage of a ticket (NS-45), on the tree and on the panel.
pub fn stage_color(stage: TicketStage) -> Color {
    match stage {
        TicketStage::Open => Color::White,
        TicketStage::Po | TicketStage::TechLeader => STAGE_BLUE,
        TicketStage::Development | TicketStage::Review => STAGE_ORANGE,
        TicketStage::Done => Color::Green,
        TicketStage::Rejected => STAGE_GRAY,
    }
}

/// The block of a panel beside an agent (NS-37): thick and in `FOCUS_COLOR` with the focus,
/// plain and dim without it. Both take one cell, so toggling the focus resizes nothing; the
/// thickness alone tells them apart where the color is weak (16 colors, a light theme).
fn pane_block(focused: bool) -> Block<'static> {
    if focused {
        Block::bordered()
            .border_type(BorderType::Thick)
            .border_style(Style::new().fg(FOCUS_COLOR))
    } else {
        Block::bordered()
            .border_type(BorderType::Plain)
            .border_style(Style::new().add_modifier(Modifier::DIM))
    }
}

/// The color of the border of a dialog of an irreversible action (NS-46).
pub const IRREVERSIBLE_COLOR: Color = Color::Red;

/// The block of an open dialog (NS-46): it has the focus, so `pane_block(true)`; in
/// `IRREVERSIBLE_COLOR` when its action has no way back (`Dialog::irreversible`) or when it
/// changes the jail of an agent (`Dialog::touches_jail`, NS-57: two rules give the red).
fn dialog_block(dialog: &Dialog) -> Block<'static> {
    let block = pane_block(true);
    if dialog.irreversible() || dialog.touches_jail() {
        block.border_style(Style::new().fg(IRREVERSIBLE_COLOR))
    } else {
        block
    }
}

/// Who gets the keys, and so the focus border (NS-46): the open dialog, else the terminal of
/// the shown agent (`App::on_terminal`), else the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focused {
    Dialog,
    Terminal,
    List,
}

/// Who has the focus border (`Focused`). The dialog comes first even if one ever opens with the
/// focus on the terminal: only one border is highlighted.
fn focused(app: &App) -> Focused {
    if app.dialog.is_some() {
        Focused::Dialog
    } else if app.on_terminal() {
        Focused::Terminal
    } else {
        Focused::List
    }
}

/// The block of the column on the left (the tree, or the settings): always `pane_block` since
/// the NS-38 (always side by side), focused when it gets the keys (`focused`: not with a dialog
/// open nor with the focus on the terminal, NS-46).
fn list_block(app: &App) -> Block<'static> {
    pane_block(focused(app) == Focused::List)
}

/// Where the cat Nick goes inside the column on the left (`inner`, inside its border; NS-51):
/// its last `MASCOT_ROWS` rows, against the left. None when the inside has fewer than
/// `MASCOT_ROWS + TREE_MIN_ROWS` rows or `MASCOT_COLS` columns: a fixed rule, so opening or
/// closing a node never shows nor hides her, and she is never drawn cut.
pub fn mascot_area(inner: Rect) -> Option<Rect> {
    (inner.height >= MASCOT_ROWS + TREE_MIN_ROWS && inner.width >= MASCOT_COLS).then(|| Rect {
        x: inner.x,
        y: inner.bottom() - MASCOT_ROWS,
        width: MASCOT_COLS,
        height: MASCOT_ROWS,
    })
}

/// What is left of `inner` for the tree (or the settings): all of it without the cat, the rows
/// above her with her.
pub fn content_area(inner: Rect) -> Rect {
    match mascot_area(inner) {
        Some(cat) => Rect {
            height: cat.y - inner.y,
            ..inner
        },
        None => inner,
    }
}

/// Where the "Miau!" bubble goes: on the right of the cat after one column of space, on her
/// last `BUBBLE_ROWS` rows. None without the cat or without the `MASCOT_COLS + 1 + BUBBLE_COLS`
/// columns: a cut bubble would not be read.
pub fn bubble_area(inner: Rect) -> Option<Rect> {
    let cat = mascot_area(inner)?;
    (inner.width >= MASCOT_COLS + 1 + BUBBLE_COLS).then(|| Rect {
        x: cat.right() + 1,
        y: cat.bottom() - BUBBLE_ROWS,
        width: BUBBLE_COLS,
        height: BUBBLE_ROWS,
    })
}

/// The column on the left (the tree or the settings): its block with `title`, the cat at its
/// bottom when she fits (`mascot_area`), and the area left for the content. The cat is not in
/// `Areas`: she changes nothing the loop and the mouse use.
fn left_column(frame: &mut Frame, app: &App, area: Rect, title: impl Into<Line<'static>>) -> Rect {
    let block = list_block(app).title(title);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    draw_mascot(frame, app, inner);
    content_area(inner)
}

/// The cat inside `inner`, when she fits: each cell two pixels of her pose (`mascot::cells`),
/// in truecolor or in the 256 palette (`App::truecolor`); a transparent cell is not touched.
/// With the bubble open and room for it, the bubble.
fn draw_mascot(frame: &mut Frame, app: &App, inner: Rect) {
    let Some(cat) = mascot_area(inner) else {
        return;
    };
    let shown = app.mascot().frame();
    let palette = app.palette();
    let color = |letter: Option<char>| letter.and_then(|c| palette.color(c));
    let buffer = frame.buffer_mut();
    for (y, row) in (cat.y..).zip(mascot::cells(shown.pose)) {
        for (x, art) in (cat.x..).zip(row) {
            let Some(symbol) = art.symbol else {
                continue;
            };
            let cell = &mut buffer[(x, y)];
            cell.set_char(symbol);
            if symbol == '▀' {
                if let Some(fg) = color(art.top) {
                    cell.set_fg(fg);
                }
                if let Some(bg) = color(art.bottom) {
                    cell.set_bg(bg);
                }
            } else if let Some(fg) = color(art.bottom) {
                cell.set_fg(fg);
            }
        }
    }
    if shown.meowing
        && let Some(bubble) = bubble_area(inner)
    {
        let inside = usize::from(BUBBLE_COLS - 2);
        let edge = "─".repeat(inside);
        let lines = vec![
            Line::from(format!("╭{edge}╮")),
            Line::from(format!("│{MEOW_TEXT:<inside$}│")),
            Line::from(format!("╰{edge}╯")),
        ];
        frame.render_widget(Paragraph::new(lines), bubble);
    }
}

/// Where each part of the screen goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Areas {
    /// Everything above the status: where the dialogs are centered.
    pub body: Rect,
    /// The list of the current screen (the whole body without an agent running).
    pub list: Rect,
    /// The panel of the shown agent, with its border (NS-37): inside it, its header, then its
    /// terminal (empty without agents).
    pub panel: Rect,
    pub header: Rect,
    pub terminal: Rect,
    pub status: Rect,
    pub help: Rect,
}

/// The layout of the screen `area`: the status and the help at the bottom, full width, taking
/// the rows they need, word wrapped (up to a third of the screen each), so a long one is not
/// cut; above them, always side by side since the NS-38 (with or without an agent): the tree
/// (or the settings) on the left (`LIST_WIDTH`, at most half the width) and the panel on the
/// right, the shown agent's or the selected node's.
pub fn layout(app: &App, area: Rect) -> Areas {
    layout_for(app, area, app.shown_agent())
}

/// The area of the terminal of `agent` on the screen `area`, as if it were the shown one: the
/// size of its PTY (at least 2x2: agent_session.rs). Each agent's header has its own height,
/// so each terminal has its own size.
pub fn agent_area(app: &App, area: Rect, agent: &RunningAgent) -> Rect {
    layout_for(app, area, Some(agent)).terminal
}

/// The panel an agent about to open gets on the screen `area` (review NS-34, P2): the same
/// count as `layout`, in the state right after the opening (one more agent, the focus on its
/// terminal, no status message). `terminal_in_panel` gives its terminal once its name is known:
/// the size of its PTY at the spawn (NS-57, D11: whatever the jail).
pub fn new_agent_panel(app: &App, area: Rect) -> Rect {
    let running = app.agents().len() + 1;
    // The help of the terminal is always one row (NS-56, D3).
    let help_rows = help_rows(app, area.width, running, 1);
    split(area, 1, help_rows).panel
}

/// The terminal of the agent `name` in `panel`: inside the border of the panel (NS-37, one cell
/// on each side, whatever the focus), below its header (`header_rows`). The one count of the
/// size of each PTY: the drawing, the mouse and the spawn take it from here. NS-57, D11: the
/// same in the jail and out of it, so releasing or jailing an agent keeps its size.
pub fn terminal_in_panel(panel: Rect, name: &str) -> Rect {
    let inner = Block::bordered().inner(panel);
    let rows = header_rows(name, inner);
    Rect {
        y: inner.y + rows,
        height: inner.height - rows,
        ..inner
    }
}

fn layout_for(app: &App, area: Rect, agent: Option<&RunningAgent>) -> Areas {
    let status_rows = status_lines(app, area.width).len();
    let help_rows = help_rows(
        app,
        area.width,
        app.agents().len(),
        help_lines(app, area.width).len(),
    );
    let mut areas = split(area, status_rows, help_rows);
    if let Some(agent) = agent.filter(|_| !areas.panel.is_empty()) {
        areas.terminal = terminal_in_panel(areas.panel, &header_name(app, agent, areas.panel));
        areas.header = header_in_panel(areas.panel, areas.terminal);
    } else {
        areas.terminal = areas.panel;
    }
    areas
}

/// The name of the agent on its panel, with `· Variante: <label>` when it had a draw (NS-91).
fn header_name(app: &App, agent: &RunningAgent, panel: Rect) -> String {
    panel_name(
        panel,
        &agent.name,
        app.variant_labels.get(&agent.id).map(String::as_str),
        app.run_settings.get(&agent.id),
    )
}

/// The PTY and its panel use the same header, including before the run is stored.
pub fn spawn_terminal(
    panel: Rect,
    name: &str,
    label: Option<&str>,
    run: Option<&crate::variants::Applied>,
) -> Rect {
    terminal_in_panel(panel, &panel_name(panel, name, label, run))
}

fn panel_name(
    panel: Rect,
    name: &str,
    label: Option<&str>,
    run: Option<&crate::variants::Applied>,
) -> String {
    let mut name = match label {
        Some(label) => format!("{name} · Variante: {label}"),
        None => name.to_owned(),
    };
    if let Some(run) = run {
        // Reserve the full warning even in jail so toggling it never resizes the PTY.
        let inner = Block::bordered().inner(panel);
        for (key, value) in [("modelo", &run.model), ("esforço", &run.effort)] {
            if value.is_empty() {
                continue;
            }
            let candidate = format!("{name} · {key} {value}");
            if header_lines(&candidate, false, inner.width).len()
                <= usize::from(header_limit(inner))
            {
                name = candidate;
            }
        }
    }
    name
}

/// The header of the panel: inside its border, from the top down to `terminal`.
fn header_in_panel(panel: Rect, terminal: Rect) -> Rect {
    let inner = Block::bordered().inner(panel);
    Rect {
        height: terminal.y - inner.y,
        ..inner
    }
}

/// The status and the help (`status_rows`, `help_rows`, up to a third of the screen each) at
/// the bottom of `area`, and above them the column on the left beside the panel: always side
/// by side since the NS-38 (decision 1), with or without an agent.
fn split(area: Rect, status_rows: usize, help_rows: usize) -> Areas {
    let rows = |lines: usize| {
        u16::try_from(lines)
            .unwrap_or(u16::MAX)
            .min((area.height / 3).max(1))
    };
    let [body, status, help] = Layout::vertical([
        Constraint::Min(0),
        Constraint::Length(rows(status_rows)),
        Constraint::Length(rows(help_rows)),
    ])
    .areas(area);
    let [list, panel] = Layout::horizontal([
        Constraint::Length(LIST_WIDTH.min(area.width / 2)),
        Constraint::Min(0),
    ])
    .areas(body);
    Areas {
        body,
        list,
        panel,
        status,
        help,
        ..Areas::default()
    }
}

/// The status message word wrapped at `width` (one empty row without a message).
fn status_lines(app: &App, width: u16) -> Vec<String> {
    if app.importing && app.status.is_none() {
        return vec!["Importando consumo…".into()];
    }
    app.status.as_deref().map_or_else(
        || vec![String::new()],
        |message| wrap_words(&printable(message), width.max(1)),
    )
}

/// The help of the moment in lines of at most `width` columns. With the focus on the terminal,
/// one line fitted to the width (NS-56, D2: never wrapped); else word wrapped.
fn help_lines(app: &App, width: u16) -> Vec<String> {
    if app.on_terminal() {
        let items = terminal_help_items(&app.shortcut().label());
        return vec![terminal_help_line(&items, width)];
    }
    wrap_words(&help_text(app), width.max(1))
}

/// Draws the whole screen without an agent's terminal (see `draw_with_terminal`).
pub fn draw(frame: &mut Frame, app: &App) {
    draw_with_terminal(frame, app, None);
}

/// Draws the whole screen (`layout`): the tree (or the settings), the panel of the shown
/// agent with `terminal` (its vt100 screen) when an agent runs, the status line and the help
/// line, and the open dialog centered over the body.
pub fn draw_with_terminal(frame: &mut Frame, app: &App, terminal: Option<&vt100::Screen>) {
    let areas = layout(app, frame.area());
    let (body, status, help) = (areas.list, areas.status, areas.help);
    match app.screen {
        Screen::Settings => draw_settings(frame, app, body),
        Screen::Tree => draw_tree(frame, app, body),
    }
    if let Some(agent) = app.shown_agent() {
        draw_agent(
            frame,
            areas.panel,
            &header_name(app, agent, areas.panel),
            app.agent_title(agent),
            agent.jail,
            focused(app) == Focused::Terminal,
            terminal,
        );
        // Reuse the bottom border. A new sample, or a round of the suite (NS-96), must never
        // resize the PTY.
        let usage = app.usage.motors.values().next();
        let caption = suite::caption(app, agent.id).or_else(|| {
            usage.filter(|m| m.total.calls > 0).map(|m| {
                Line::from(format!(
                    " {} · contexto {} ",
                    compact_usage(&m.total),
                    metric(m.total.peak)
                ))
            })
        });
        if let Some(caption) = caption
            && areas.panel.height > 1
            && areas.panel.width > 4
        {
            let footer = Rect::new(
                areas.panel.x + 2,
                areas.panel.bottom() - 1,
                areas.panel.width - 4,
                1,
            );
            frame.render_widget(caption, footer);
        }
    } else {
        draw_node_panel(frame, app, areas.panel);
    }
    let status_lines = status_lines(app, frame.area().width);
    let help_lines = help_lines(app, frame.area().width);
    if app.status.is_some() || app.importing {
        let lines: Vec<Line> = status_lines.into_iter().map(Line::from).collect();
        frame.render_widget(Paragraph::new(lines), status);
    }
    let alert = !app.on_terminal() && app.dialog.is_none() && instructions_alert(app).is_some();
    let help_lines: Vec<Line> = help_lines
        .into_iter()
        .map(|row| help_line(row, alert))
        .collect();
    frame.render_widget(Paragraph::new(help_lines), help);
    match &app.dialog {
        // The preview of the prompt takes almost the whole screen (NS-35).
        Some(
            dialog @ Dialog::ConfirmPrompt {
                precheck,
                rendered,
                engine,
                scroll,
                ..
            },
        ) => draw_prompt(
            frame,
            prompt_area(frame.area(), areas),
            dialog,
            Preview {
                precheck,
                rendered,
                engine: *engine,
            },
            *scroll,
        ),
        Some(dialog @ Dialog::Usage { scroll }) => {
            let area = prompt_area(frame.area(), areas).inner(ratatui::layout::Margin::new(1, 1));
            let scope = match app.selected() {
                NodeId::Project(_) => "Projeto",
                NodeId::Epic(_) => "Épico",
                NodeId::Ticket(_) => "Ticket",
                NodeId::Agent(_) => "Agente",
                NodeId::ReviewChecks(_) => "Suíte",
                NodeId::Module(_) => "",
            };
            let block = dialog_block(dialog).title(format!(" Consumo · {scope} "));
            let body = block.inner(area);
            let lines = usage_lines(app, body.width);
            let start = (*scroll).min(lines.len().saturating_sub(body.height as usize));
            frame.render_widget(Clear, area);
            frame.render_widget(block, area);
            frame.render_widget(
                Paragraph::new(
                    lines
                        .into_iter()
                        .skip(start)
                        .take(body.height as usize)
                        .map(Line::from)
                        .collect::<Vec<_>>(),
                ),
                body,
            );
        }
        Some(dialog) => draw_dialog(frame, app, dialog, areas.body),
        None => {}
    }
}

/// `text` broken into lines of at most `width` columns, at the spaces; a word longer than the
/// width is split. Exact, unlike `wrapped_rows`, so the status gets the rows it uses.
fn wrap_words(text: &str, width: u16) -> Vec<String> {
    let width = usize::from(width.max(1));
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        let used = Span::raw(line.as_str()).width();
        let size = Span::raw(word).width();
        if !line.is_empty() && used + 1 + size <= width {
            line.push(' ');
            line.push_str(word);
            continue;
        }
        if !line.is_empty() {
            lines.push(std::mem::take(&mut line));
        }
        for c in word.chars() {
            if Span::raw(line.as_str()).width() + Span::raw(c.to_string()).width() > width {
                lines.push(std::mem::take(&mut line));
            }
            line.push(c);
        }
    }
    lines.push(line);
    lines
}

/// The place of the help, with the filters of the tree (the hidden tickets, the done ones since
/// the NS-54, only the active agents), in the order of the help: `f`, `d`, `v`.
type HelpState = (Place, bool, bool, bool);

/// The state of the help of `app` now.
/// The place is `App::place`, the one the keys are handled by (NS-59).
fn help_state(app: &App) -> HelpState {
    let (show_hidden, only_active) = app.filters();
    (app.place(), show_hidden, app.hide_done(), only_active)
}

/// The keys of the selected node, in the help line. With the focus on the terminal, only the
/// way back (every other key is the program's). With agents running, `v` says how many there
/// are and how many are marked.
fn help_text(app: &App) -> String {
    let count = (!app.agents().is_empty()).then(|| agents_count(app));
    help_text_for(
        app,
        help_state(app),
        app.on_terminal(),
        app.dialog.as_ref(),
        count,
        Marks {
            alert: instructions_alert(app).is_some(),
            review: app.on_review_agent(),
            passed: app.selected_suite_passed(),
        },
    )
}

/// What changes the help of a node besides its place.
#[derive(Debug, Clone, Copy, Default)]
struct Marks {
    /// The cleanup of the instructions of the project is due (NS-94).
    alert: bool,
    /// The agent is a Review of a ticket, which can have a new round of the suite (NS-96).
    review: bool,
    /// The suite of the node passed: it is not for the agent to run (NS-109).
    passed: bool,
}

/// The alert of the instructions of the project selected (NS-94, D14), from its row.
fn instructions_alert(app: &App) -> Option<&str> {
    let NodeId::Project(id) = app.selected() else {
        return None;
    };
    app.project_row(id)?.instructions_alert.as_deref()
}

/// The item of the `i` with the alert (D14), in red on the help.
const INSTRUCTIONS_ALERT_ITEM: &str = "i instruções (limpeza pendente)";

/// The columns (start, width, in chars) of `row` that show `item`: whole, or broken by the
/// width at a space (its start at the end of the row, its end at the start of the row).
fn red_ranges(row: &str, item: &str) -> Vec<(usize, usize)> {
    let chars = |text: &str| text.chars().count();
    if let Some(at) = row.find(item) {
        return vec![(chars(&row[..at]), chars(item))];
    }
    let mut ranges = Vec::new();
    let cuts: Vec<usize> = item.match_indices(' ').map(|(at, _)| at).collect();
    // The end of the item at the start of the row (the longest that fits).
    if let Some(tail) = cuts
        .iter()
        .map(|at| &item[at + 1..])
        .find(|tail| row == *tail || row.starts_with(&format!("{tail} ")))
    {
        ranges.push((0, chars(tail)));
    }
    // The start of the item at the end of the row.
    if let Some(head) = cuts
        .iter()
        .rev()
        .map(|at| &item[..*at])
        .find(|head| row == *head || row.ends_with(&format!(" {head}")))
    {
        ranges.push((chars(row) - chars(head), chars(head)));
    }
    ranges
}

/// A row of the help, dim, with the item of the alert in red (D14).
fn help_line(row: String, alert: bool) -> Line<'static> {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let ranges = if alert {
        red_ranges(&row, INSTRUCTIONS_ALERT_ITEM)
    } else {
        Vec::new()
    };
    if ranges.is_empty() {
        return Line::styled(row, dim);
    }
    let chars: Vec<char> = row.chars().collect();
    let mut spans = Vec::new();
    let mut at = 0;
    for (start, width) in ranges {
        spans.push(Span::styled(
            chars[at..start].iter().collect::<String>(),
            dim,
        ));
        spans.push(Span::styled(
            chars[start..start + width].iter().collect::<String>(),
            Style::new().fg(Color::Red),
        ));
        at = start + width;
    }
    spans.push(Span::styled(chars[at..].iter().collect::<String>(), dim));
    Line::from(spans)
}

/// The body of the dialog "Instruções do projeto" (NS-92): the state, one line per item (marked
/// in text, `✓`/`✗`/`–`, not only by color), the last cleanup, the ticket of migration open and
/// the buttons of the state.
fn instructions_lines(view: &InstructionsView, width: u16, budget: usize) -> Vec<Line<'static>> {
    let report = &view.report;
    let mut texts = vec![
        format!("Projeto: {}", printable(&view.project.name)),
        crate::instructions::state_line(report),
    ];
    // NS-94, D14: the reasons of the alert below the state, in red (`alert_rows`).
    let above: usize = texts
        .iter()
        .map(|text| wrap_words(text, width).len().max(1))
        .sum();
    let alert_rows = match &view.alert {
        Some(alert) => {
            let text = format!("Limpeza das instruções pendente: {alert}");
            let rows = wrap_words(&text, width).len().max(1);
            texts.push(text);
            above..above + rows
        }
        None => 0..0,
    };
    // NS-94: the ticket open right below, so the cut of a small screen never hides it.
    if let Some(key) = &view.open_ticket {
        // Review of the NS-94, 2: by its kind.
        let kind = match view.open_kind {
            crate::tickets::InstructionKind::Migration => "migração",
            crate::tickets::InstructionKind::Cleanup => "limpeza",
        };
        texts.push(format!("Ticket de {kind} aberto: {}", printable(key)));
    }
    texts.push(String::new());
    texts.extend(crate::instructions::item_lines(report));
    texts.push(format!(
        "Validação: {}.",
        crate::instructions::validation_counts(report)
    ));
    texts.push(String::new());
    texts.push(crate::instructions::cleanup_line(view.last.as_ref()));
    if let Some(last) = &view.last {
        if let Some(growth) = crate::instructions::growth(report, last) {
            texts.push(format!("Crescimento desde a última limpeza: {growth}%."));
        }
        texts.push(format!(
            "Consumo da última limpeza: {}.",
            view.consumption.as_deref().unwrap_or("sem dados")
        ));
    }
    // Review of the NS-92, 5: the rows broken here at the width of the box, so the buttons below
    // them always fit: the rows that do not are cut, with one that says how many.
    let mut rows: Vec<String> = texts
        .iter()
        .flat_map(|text| {
            let wrapped = wrap_words(text, width);
            if wrapped.is_empty() {
                vec![String::new()]
            } else {
                wrapped
            }
        })
        .collect();
    let buttons = instructions_buttons(view);
    let button_rows = buttons.width().div_ceil(usize::from(width.max(1))).max(1);
    let room = budget.saturating_sub(button_rows + 1);
    let mut lines: Vec<Line<'static>> = Vec::new();
    let red = |(at, row): (usize, String)| {
        if alert_rows.contains(&at) {
            Line::styled(row, Style::new().fg(Color::Red))
        } else {
            Line::from(row)
        }
    };
    if rows.len() > room {
        let kept = room.saturating_sub(1);
        let cut = rows.len() - kept;
        rows.truncate(kept);
        lines.extend(rows.into_iter().enumerate().map(red));
        lines.push(Line::styled(
            format!("… mais {cut} linhas que não cabem: aumente o terminal para ver tudo"),
            Style::new().add_modifier(Modifier::DIM),
        ));
    } else {
        lines.extend(rows.into_iter().enumerate().map(red));
    }
    lines.push(Line::from(""));
    lines.push(buttons);
    lines
}

/// The buttons of the dialog "Instruções do projeto", the one in focus reversed.
fn instructions_buttons(view: &InstructionsView) -> Line<'static> {
    let mut buttons = Vec::new();
    for button in view.buttons() {
        if !buttons.is_empty() {
            buttons.push(Span::raw("   "));
        }
        let label = match button {
            InstructionsButton::CreateMissing => "[ Criar o que falta ]",
            // NS-94, D10: the ticket by its kind.
            InstructionsButton::CreateTicket => match view.ticket_kind() {
                crate::tickets::InstructionKind::Migration => "[ Criar ticket de migração ]",
                crate::tickets::InstructionKind::Cleanup => "[ Criar ticket de limpeza ]",
            },
            InstructionsButton::Close => "[ Fechar ]",
        };
        let style = if button == view.focus {
            Style::new().add_modifier(Modifier::REVERSED)
        } else {
            Style::new()
        };
        buttons.push(Span::styled(label, style));
    }
    Line::from(buttons)
}

/// The keys of an open dialog.
fn dialog_keys(dialog: &Dialog) -> &'static str {
    match dialog {
        Dialog::AddPath { .. } => "Enter confirmar · Esc cancelar",
        Dialog::NeedsConfig { .. } => "←/→/Tab escolher · Enter acionar · Esc cancelar",
        Dialog::Config(_) => {
            "↑/↓/Tab trocar de campo · Espaço/←/→ alternar true/false · Enter próximo/acionar · \
             Esc cancelar"
        }
        Dialog::ConfirmRemove { .. } => "s remover · qualquer outra tecla cancela",
        Dialog::NewTicket { .. } => "Tab trocar de campo · Enter confirmar · Esc cancelar",
        Dialog::EditTitle { .. } => "Enter confirmar · Esc cancelar",
        Dialog::ConfirmHide { .. } => "s ocultar · qualquer outra tecla cancela",
        Dialog::EditEpicTitle { .. } => "Enter confirmar · Esc cancelar",
        Dialog::ConfirmHideEpic { .. } => "s ocultar · qualquer outra tecla cancela",
        Dialog::EditEpicId { .. } => "Enter confirmar · Esc cancelar",
        Dialog::ConfirmEditEpicId { .. } => "s trocar · qualquer outra tecla cancela",
        Dialog::ProjectReads { .. } => "↑/↓ escolher · Enter/Espaço alternar · Esc fechar",
        Dialog::ConfirmProjectRead { .. } => "s ligar · qualquer outra tecla cancela",
        Dialog::ProjectInstructions(_) => "←/→/Tab escolher · Enter acionar · Esc fechar",
        Dialog::ConfirmAdoptInstructions { .. } => "s criar · qualquer outra tecla volta",
        Dialog::ConfirmMigrationTicket { .. } => "s criar · qualquer outra tecla volta",
        Dialog::MoveTicket { .. } => "↑/↓ escolher · Enter mover · Esc cancelar",
        Dialog::ChooseRole { .. } => "↑/↓ escolher · Enter confirmar · Esc cancelar",
        Dialog::ChooseType { back: Some(_), .. } => "↑/↓ escolher · Enter abrir · Esc voltar",
        Dialog::ChooseType { back: None, .. } => "↑/↓ escolher · Enter abrir · Esc cancelar",
        Dialog::VariantDraw { .. } | Dialog::ChooseEngine { .. } | Dialog::ChooseSession { .. } => {
            "↑/↓ escolher · Enter confirmar · Esc cancelar"
        }
        Dialog::LinkSession { .. } => "Enter vincular · Esc cancelar",
        Dialog::ConfirmLinkInUse { .. } => "s abrir · qualquer outra tecla cancela",
        Dialog::StageForm { .. } => {
            "Tab/↑/↓ trocar de campo · Enter confirmar (no campo do editor: abrir o editor) · \
             Esc cancelar"
        }
        Dialog::Usage { .. } => "↑/↓/PgUp/PgDn/Home/End rolar · Esc fechar",
        Dialog::ConfirmPrompt { .. } => PROMPT_KEYS,
        Dialog::AskChecks { .. } => "↑/↓ escolher · Enter confirmar · Esc cancelar",
        Dialog::ConfirmResumeChecks { .. } => "s retomar · qualquer outra tecla cancela",
        Dialog::ConfirmDropChecks { running: true, .. } => {
            "s cancelar a suíte · qualquer outra tecla volta"
        }
        Dialog::ConfirmDropChecks { running: false, .. } => {
            "s descartar · qualquer outra tecla volta"
        }
        Dialog::ConfirmStaleGiveBack { .. } => "s devolver · qualquer outra tecla cancela",
        Dialog::GiveBack { .. } => "↑/↓ escolher · Enter confirmar · Esc cancelar",
        Dialog::AgentError { .. } => "Enter/Esc fechar",
        Dialog::ConfirmEndAgent { .. } => "s encerrar · qualquer outra tecla cancela",
        Dialog::ConfirmJailToggle { release: true, .. } => {
            "s liberar · qualquer outra tecla cancela"
        }
        Dialog::ConfirmJailToggle { release: false, .. } => {
            "s prender · qualquer outra tecla cancela"
        }
        Dialog::ConversationLost { .. } => {
            "a arquivar · n abrir novo agente nesta etapa · Esc cancelar"
        }
        Dialog::ConfirmArchive { .. } => "s arquivar · qualquer outra tecla cancela",
        Dialog::ConfirmDeleteAgent { .. } => "s continuar · qualquer outra tecla cancela",
        Dialog::ConfirmDeleteAgentAgain { .. } => "s apagar · qualquer outra tecla cancela",
        Dialog::ConfirmQuit => "s encerrar e sair · qualquer outra tecla cancela",
        Dialog::CaptureShortcut { .. } => "Esc cancelar",
        Dialog::ChooseTicketStage { .. } => "↑/↓ escolher · Enter escolher · Esc cancelar",
        Dialog::RejectReason { .. } => "Enter confirmar · Esc cancelar",
        Dialog::ConfirmStageChange {
            to: TicketStage::Rejected,
            ..
        } => "s rejeitar · qualquer outra tecla cancela",
        Dialog::ConfirmStageChange { .. } => "s mudar · qualquer outra tecla cancela",
        Dialog::EditId { .. } => "Enter confirmar · Esc cancelar",
        Dialog::ConfirmEditId { .. } => "s trocar · qualquer outra tecla cancela",
    }
}

/// `help_text` in a given state: the place with the filters, the focus on the terminal, the
/// open dialog, and the count of the agents (`None` without agents running). On the tree: the
/// visible rows of `bindings::BINDINGS` on the place, in the order of the table (NS-59): the
/// keys of the node, then the filters (`v` always, as the view of before, which worked without
/// agents too, with the count after it), then `q sair`.
fn help_text_for(
    app: &App,
    (place, show_hidden, hide_done, only_active): HelpState,
    on_terminal: bool,
    dialog: Option<&Dialog>,
    count: Option<String>,
    marks: Marks,
) -> String {
    let shortcut = app.shortcut().label();
    if on_terminal {
        return terminal_help_items(&shortcut).join(" · ");
    }
    if let Some(dialog) = dialog {
        return dialog_keys(dialog).to_string();
    }
    let filters = (show_hidden, hide_done, only_active);
    let items: Vec<String> = BINDINGS
        .iter()
        .filter(|binding| binding.context.covers(Query::Place(place)))
        .filter_map(|binding| help_item(binding, filters, &shortcut, count.as_deref(), marks))
        .collect();
    items.join(" · ")
}

/// The item of `binding` on the help, or `None` when it is hidden: `"{label} {text}"`, the
/// text of a filter by its state now (`filters`: `f`, `d`, `v`), the count of the agents after
/// the `v`, and the reserved `shortcut` in the place of the label of its rows.
fn help_item(
    binding: &Binding,
    (show_hidden, hide_done, only_active): (bool, bool, bool),
    shortcut: &str,
    count: Option<&str>,
    marks: Marks,
) -> Option<String> {
    let label = binding.label;
    Some(match binding.text {
        Text::Hidden => return None,
        Text::Static(text) => format!("{label} {text}"),
        // NS-94, D14: the `i` of a project whose cleanup is due.
        Text::Instructions(normal, due) => {
            format!("{label} {}", if marks.alert { due } else { normal })
        }
        Text::Filter(filter, on, off) => {
            let now = match filter {
                Filter::ShowHidden => show_hidden,
                Filter::HideDone => hide_done,
                Filter::OnlyActive => only_active,
            };
            let text = if now { on } else { off };
            match count {
                Some(count) if filter == Filter::OnlyActive => format!("{label} {text} ({count})"),
                _ => format!("{label} {text}"),
            }
        }
        Text::Round(text) if marks.review => format!("{label} {text}"),
        Text::Round(_) => return None,
        Text::NotPassed(_) if marks.passed => return None,
        Text::NotPassed(text) => format!("{label} {text}"),
        Text::Shortcut(suffix) => format!("{shortcut} {suffix}"),
    })
}

/// The items of the help with the focus on the terminal, in the order of priority (NS-56, D1):
/// the way back with the reserved `shortcut` (the visible row of the terminal in
/// `bindings::BINDINGS`, NS-59), then the Alt+Enter, always (NS-49: the new line of the
/// `claude` on any terminal; the Shift+Enter only works with the kitty keyboard protocol, and
/// isn't shown), then the Shift+clique (NS-56, D5: the nick captures the mouse, so the outer
/// terminal only selects and opens its menu with the Shift). The last two are no key of the
/// nick (`bindings::TERMINAL_NOTES`). `help_text_for` joins them all, `terminal_help_line` fits
/// them.
fn terminal_help_items(shortcut: &str) -> [String; 3] {
    let back = BINDINGS
        .iter()
        .filter(|binding| binding.context == Context::Terminal)
        .find_map(|binding| {
            help_item(
                binding,
                (false, false, false),
                shortcut,
                None,
                Marks::default(),
            )
        })
        .unwrap_or_default();
    let [newline, mouse] = TERMINAL_NOTES;
    [back, newline.to_string(), mouse.to_string()]
}

/// The `items` joined with ` · ` in one line of at most `width` columns (NS-56, D2): the longest
/// prefix of whole items that fits, so the last ones go first and the line never wraps. When
/// not even the first one fits, it is cut with `…` (`marquee::ellipsize`).
fn terminal_help_line(items: &[String], width: u16) -> String {
    let width = usize::from(width);
    let mut line = String::new();
    for item in items {
        let next = if line.is_empty() {
            item.clone()
        } else {
            format!("{line} · {item}")
        };
        if Span::raw(next.as_str()).width() > width {
            break;
        }
        line = next;
    }
    match items.first() {
        Some(first) if line.is_empty() => marquee::ellipsize(&[Span::raw(first.clone())], width)
            .iter()
            .map(|span| span.content.as_ref())
            .collect(),
        _ => line,
    }
}

/// Every state of the help without a dialog: each kind of node with the 8 combinations of the
/// three filters (NS-54: 8 × 8; NS-57: 11 kinds; NS-96: 20), and the settings. `help_rows`
/// reserves rows for the longest of them.
const HELP_STATES: [HelpState; 161] = help_states();

const fn help_states() -> [HelpState; 161] {
    let mut states = [(Place::Settings, false, false, false); 161];
    let mut at = 0;
    while at < 160 {
        let filters = at % 8;
        states[at] = (
            TREE_PLACES[at / 8],
            filters & 1 != 0,
            filters & 2 != 0,
            filters & 4 != 0,
        );
        at += 1;
    }
    states
}

/// The rows reserved for the help with `running` agents (review NS-34, P1): never fewer than
/// the longest help of the tree (`HELP_STATES`), with the longest count (`N, N com saída
/// nova`), whatever the node, the filters, the focus, the dialog or the marks. So moving on
/// the tree, toggling the focus or a new mark does not resize every terminal (each resize
/// redraws every claude and marks the hidden ones). The shorter help of the moment (`rows`, from
/// `help_lines`) is drawn in the same rows. Without agents, the rows of the help itself.
fn help_rows(app: &App, width: u16, running: usize, rows: usize) -> usize {
    if running == 0 {
        return rows;
    }
    let key = (width, running, app.shortcut());
    let reserve = match app.help_reserve {
        Some((of, reserve)) if of == key => reserve,
        Some(_) | None => longest_help(app, width, running),
    };
    rows.max(reserve)
}

/// Counts the rows of `help_rows` for the screen of `width` columns, when the width, the number of
/// agents or the shortcut changed: on the update of the state, never on the drawing.
pub fn keep_help_rows(app: &mut App, width: u16) {
    let running = app.agents().len();
    let key = (width, running, app.shortcut());
    if running > 0 && app.help_reserve.is_none_or(|(of, _)| of != key) {
        app.help_reserve = Some((key, longest_help(app, width, running)));
    }
}

/// The rows of the longest help of the tree in `width` columns with `running` agents.
fn longest_help(app: &App, width: u16, running: usize) -> usize {
    let count = format!("{running}, {running} com saída nova");
    HELP_STATES
        .into_iter()
        .map(|state| {
            // The longest one: with the alert of the `i` (NS-94) and the round (NS-96).
            let marks = Marks {
                alert: true,
                review: true,
                passed: false,
            };
            let text = help_text_for(app, state, false, None, Some(count.clone()), marks);
            wrap_words(&text, width.max(1)).len()
        })
        .fold(0, usize::max)
}

/// `3` or `3, 1 com saída nova`: the running agents and the marked ones.
fn agents_count(app: &App) -> String {
    let total = app.agents().len();
    match app.agents().iter().filter(|agent| agent.unseen).count() {
        0 => total.to_string(),
        unseen => format!("{total}, {unseen} com saída nova"),
    }
}

/// The warning of an agent out of the jail (the text of `jail_print_status` off), in red and
/// bold in its header.
const OFF_JAIL: &str = "FORA DA JAIL: o agente roda direto no seu shell";

/// The header of an agent without a title, word wrapped at `width` (decision of the user in the
/// NS-34: the warning out of the jail is never cut): its name and whether it runs in the jail;
/// out of it, the warning in red and bold. The one `header_rows` counts (NS-63, D1: the height
/// of the header never depends on the title).
fn header_lines(name: &str, jail: bool, width: u16) -> Vec<Line<'static>> {
    styled_header(&format!("{} · ", printable(name)), jail, width)
}

/// The header of an agent with the `title` of its ticket or epic between its name and the
/// warning (NS-63): `<name> · <title> · <warning>`, word wrapped at `width`. NS-63, D2: it must
/// fit in the `rows` the header has without a title (`header_rows`), so only the title is cut:
/// whole when it fits, else shortened grapheme by grapheme from its end with `…`
/// (`marquee::ellipsize`), down to `…` alone; when not even that fits (or the header without a
/// title does not fit either, capped), the title is left out and the header is `header_lines`.
/// In the jail, a title may wrap into the rows the warning out of the jail would take.
fn header_lines_titled(
    name: &str,
    title: Option<&str>,
    jail: bool,
    width: u16,
    rows: u16,
) -> Vec<Line<'static>> {
    let name = printable(name);
    let title = title.map(printable).filter(|title| !title.is_empty());
    let Some(title) = title else {
        return header_lines(&name, jail, width);
    };
    let warning = if jail { "na jail" } else { OFF_JAIL };
    let end = if jail { "" } else { "." };
    let fits = |title: &str| {
        let text = format!("{name} · {title} · {warning}{end}");
        wrap_words(&text, width).len() <= usize::from(rows)
    };
    let title = [Span::raw(title)];
    // Linear, from the longest to the shortest (D2): the rows of `wrap_words` do not always go
    // down with the text (it breaks at words), so a binary search could skip one that fits.
    let fitting = (1..=marquee::width(&title)).rev().find_map(|room| {
        let cut: String = marquee::ellipsize(&title, room)
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        fits(&cut).then_some(cut)
    });
    match fitting {
        Some(cut) => styled_header(&format!("{name} · {cut} · "), jail, width),
        None => header_lines(&name, jail, width),
    }
}

/// The header `<start><warning>`, word wrapped at `width`: out of the jail, the warning in red
/// and bold (and the final dot not), the rest with the style of the row.
fn styled_header(start: &str, jail: bool, width: u16) -> Vec<Line<'static>> {
    let warning = if jail { "na jail" } else { OFF_JAIL };
    let text = format!("{start}{warning}{}", if jail { "" } else { "." });
    // The characters of the warning, in `text`, to paint red.
    let red = start.chars().count()..start.chars().count() + warning.chars().count();
    let chars: Vec<char> = text.chars().collect();
    let mut at = 0;
    wrap_words(&text, width)
        .into_iter()
        .map(|line| {
            // Each wrapped line is the next piece of the text, after the spaces it broke at.
            let len = line.chars().count();
            while at < chars.len() && chars[at] == ' ' && !line.starts_with(' ') {
                at += 1;
            }
            let mut spans: Vec<Span<'static>> = Vec::new();
            for (i, c) in (at..at + len).zip(line.chars()) {
                let style = if !jail && red.contains(&i) {
                    Style::new().fg(Color::Red).add_modifier(Modifier::BOLD)
                } else {
                    Style::new()
                };
                match spans.last_mut() {
                    Some(span) if span.style == style => span.content.to_mut().push(c),
                    _ => spans.push(Span::styled(c.to_string(), style)),
                }
            }
            at += len;
            Line::from(spans)
        })
        .collect()
}

fn header_limit(panel: Rect) -> u16 {
    (panel.height / 3).max(1).min(panel.height)
}

/// The rows of the header of an agent in `panel`: the lines it wraps into, up to a third of
/// the panel (at least one). NS-57, D11 (decision of the user): the most of its version in the
/// jail and of its version out of it (in practice, the one out of it), so the height does not
/// depend on the jail; in the jail, the rows to spare stay blank (and may serve more
/// information some day). NS-63, D1: it never counts the title of the ticket or epic (the
/// size of the PTY comes from here, through `terminal_in_panel`), so editing a title never
/// resizes the agent; without a title the rows to spare stay blank, with one they may get the
/// rest of the title (`header_lines_titled`).
fn header_rows(name: &str, panel: Rect) -> u16 {
    let lines = [true, false]
        .map(|jail| header_lines(name, jail, panel.width).len())
        .into_iter()
        .max()
        .unwrap_or(1);
    u16::try_from(lines)
        .unwrap_or(u16::MAX)
        .min(header_limit(panel))
}

/// The panel of an agent in `area`: its border (`pane_block`, thick and cyan when `focused`),
/// and inside it its header (wrapped, `header_rows`, with the `title` of its ticket or epic when
/// there is one: `header_lines_titled`, NS-63) and its terminal below it, the same split as
/// `layout` (`terminal_in_panel`, which never counts the title: NS-63, D1).
pub fn draw_agent(
    frame: &mut Frame,
    area: Rect,
    name: &str,
    title: Option<&str>,
    jail: bool,
    focused: bool,
    terminal: Option<&vt100::Screen>,
) {
    frame.render_widget(pane_block(focused), area);
    let below = terminal_in_panel(area, name);
    let header = header_in_panel(area, below);
    let lines: Vec<Line> = header_lines_titled(name, title, jail, header.width, header.height)
        .into_iter()
        .take(usize::from(header.height))
        .collect();
    frame.render_widget(Paragraph::new(lines), header);
    if let Some(screen) = terminal {
        // The program's cursor, hidden while the history is scrolled (it is not on screen).
        let mut cursor = Cursor::default();
        if screen.scrollback() > 0 || screen.hide_cursor() {
            cursor.hide();
        }
        frame.render_widget(PseudoTerminal::new(screen).cursor(cursor), below);
    }
}

fn selected_style() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

/// Global shortcut and engines, followed by the version of this nick.
fn draw_settings(frame: &mut Frame, app: &App, area: Rect) {
    let default = if app.shortcut_stored {
        ""
    } else {
        " (padrão)"
    };
    let active = app.engines.active(&app.deps);
    let labels = if active.is_empty() {
        "nenhum encontrado no PATH".to_string()
    } else {
        active
            .iter()
            .map(|&e| {
                if app.deps.has(e) {
                    e.label().to_string()
                } else {
                    format!("{} (fora do PATH)", e.label())
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mode = if app.engines.chosen.is_none() {
        " (automático)"
    } else {
        ""
    };
    let lines = vec![
        Line::raw(format!(
            "Atalho para alternar entre a lista e o terminal: {}{default}",
            app.shortcut().label()
        )),
        Line::raw(format!("Motores ativos: {labels}{mode}")),
        Line::raw(format!(
            "Motor preferido: {}",
            if active.is_empty() {
                "nenhum"
            } else {
                app.engines.preferred(&app.deps).label()
            }
        )),
        // The version and the commit of this nick (NS-52).
        Line::raw(format!("Versão: {}", version::long())),
    ];
    let content = left_column(frame, app, area, " Configurações ");
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), content);
}

/// The mark of a stage on the tree: `[<label>]`, and `[✓ Concluído]` for the done ones (which
/// stay on the tree: only `o` hides a ticket), in the color of the stage (NS-45).
fn stage_mark(key: &str) -> Span<'static> {
    stage_span(key, true)
}

/// A stage in its color (`stage_color`, NS-45): `[<label>]` with `brackets` (the tree), the label
/// alone without (the "Etapa atual:" of the panel); Done is always `[✓ Concluído]`, and Rejected
/// `[✗ Rejeitado]` (NS-61, D9). An unknown key shows raw, with no color.
fn stage_span(key: &str, brackets: bool) -> Span<'static> {
    let Some(stage) = TicketStage::from_key(key) else {
        let raw = printable(key);
        return Span::raw(if brackets { format!("[{raw}]") } else { raw });
    };
    let text = match stage {
        TicketStage::Done => format!("[✓ {}]", stage.label()),
        TicketStage::Rejected => format!("[✗ {}]", stage.label()),
        _ if brackets => format!("[{}]", stage.label()),
        _ => stage.label().to_string(),
    };
    Span::styled(text, Style::new().fg(stage_color(stage)))
}

/// The label of a project on the tree: its name in bold (NS-73) and, unavailable, the mark, not
/// bold (the path goes to the panel, to fit in 40 columns); dimmed when unavailable (the name
/// bold and dimmed).
fn project_spans(row: &Row) -> (Vec<Span<'static>>, Style) {
    let mut spans = vec![Span::styled(
        printable(&row.project.name),
        Style::new().add_modifier(Modifier::BOLD),
    )];
    let mut style = Style::new();
    if let Some(mark) = projects::unavailable_text(row.availability) {
        spans.push(Span::raw("  "));
        spans.push(Span::raw(mark));
        style = style.add_modifier(Modifier::DIM);
    }
    // NS-82: its config lacks keys of the registry; `c` updates it.
    if !row.missing.is_empty() {
        spans.push(Span::styled(
            " · atualizar configuração",
            Style::new().fg(Color::Red),
        ));
    }
    (spans, style)
}

/// The label of a ticket: `<ID>  [<etapa>]  <título>  [provisório]  [oculto]` (the stage right
/// after the ID: the end of the row is cut at 40 columns, NS-36); dimmed when hidden; a rejected
/// one in `STAGE_GRAY`, the whole label (NS-61, D9: the style of the row, so the `…` and the
/// window of the marquee keep it).
fn ticket_spans(ticket: &Ticket) -> (Vec<Span<'static>>, Style) {
    let mut spans = vec![
        Span::raw(printable(&ticket.key)),
        Span::raw("  "),
        stage_mark(&ticket.stage),
        Span::raw("  "),
        Span::raw(printable(&ticket.title)),
    ];
    if ticket.is_provisional {
        spans.push(Span::raw("  [provisório]"));
    }
    let mut style = Style::new();
    if ticket.hidden_at.is_some() {
        spans.push(Span::raw("  [oculto]"));
        style = style.add_modifier(Modifier::DIM);
    }
    if tickets::is_rejected(ticket) {
        style = style.fg(STAGE_GRAY);
    }
    (spans, style)
}

/// The label of an epic (NS-40): `<ID>  [épico]  [aberto|concluído]  <título>  [provisório]
/// [oculto]`, the `[épico]` in bold right after the ID, so the 34 columns of depth 2 keep it; the
/// state (NS-54) right after it, whole in the 30 columns the label has at depth 2 with an ID of up
/// to 8 characters (decisions of the user in the validation: after the title the cut took it
/// away, and an open epic says `[aberto]`); the ID and the title in
/// `EPIC_COLOR` (NS-45), the marks with no color; dimmed when hidden, as a ticket.
fn epic_spans(epic: &Epic) -> (Vec<Span<'static>>, Style) {
    let purple = Style::new().fg(EPIC_COLOR);
    let mut spans = vec![
        Span::styled(printable(&epic.key), purple),
        Span::raw("  "),
        Span::styled("[épico]", Style::new().add_modifier(Modifier::BOLD)),
    ];
    // NS-54: the state, open or done, with no new color.
    spans.push(Span::raw(if epic.done_at.is_some() {
        "  [concluído]"
    } else {
        "  [aberto]"
    }));
    spans.push(Span::raw("  "));
    spans.push(Span::styled(printable(&epic.title), purple));
    if epic.is_provisional {
        spans.push(Span::raw("  [provisório]"));
    }
    let mut style = Style::new();
    if epic.hidden_at.is_some() {
        spans.push(Span::raw("  [oculto]"));
        style = style.add_modifier(Modifier::DIM);
    }
    (spans, style)
}

/// The state of an agent record: `● vivo` (this nick runs it), `ativo em outro nick` (an active
/// row without a session here), `arquivado`, `parado` (NS-39, the `encerrado` of before), or
/// `estado desconhecido` (a state this nick does not know: review of the NS-39, point 6).
fn agent_state(app: &App, agent: &Agent) -> &'static str {
    if app.agent(agent.id).is_some() {
        return "● vivo";
    }
    match AgentState::from_key(&agent.state) {
        Some(AgentState::Active) => "ativo em outro nick",
        Some(AgentState::Archived) => "arquivado",
        Some(AgentState::Stopped) => "parado",
        None => "estado desconhecido",
    }
}

/// The label of an agent: `<Etapa>  <estado>`, `[FORA DA JAIL]` in red (live out of the jail),
/// its engine (NS-70: `Claude` or `Codex`), then the date it was opened. A marked agent (always
/// live) shows `● saída nova` in the place of `● vivo`: at depth 3 the tree has 28 columns, and the
/// mark must never be cut (review of the NS-38, P1); the warning of the jail, whole in the header
/// of the panel, comes after it. At depth 4 the engine may be cut (review of the NS-70, finding 4,
/// accepted by the user): it is always in the panel of the agent (`Motor:`). The
/// state and the marks before the date, so the 40 columns keep them (as the stage after the ID
/// of a ticket); not live, dimmed.
fn agent_spans(app: &App, agent: &Agent) -> (Vec<Span<'static>>, Style) {
    let live = app.agent(agent.id);
    let state = match live {
        Some(live) if live.unseen => "● saída nova",
        // Marked as a hidden ticket is (`[oculto]`), and shown only with the filter `f` (NS-39).
        None if agent.state == AgentState::Archived.key() => "[arquivado]",
        _ => agent_state(app, agent),
    };
    let mut spans = vec![
        Span::raw(printable(&tickets::stage_label(&agent.stage))),
        Span::raw("  "),
        Span::raw(state),
    ];
    let mut style = Style::new();
    match live {
        Some(live) if !live.jail => {
            spans.push(Span::raw("  "));
            spans.push(Span::styled("[FORA DA JAIL]", Style::new().fg(Color::Red)));
        }
        Some(_) => {}
        None => style = style.add_modifier(Modifier::DIM),
    }
    // NS-96: before the engine: the end of a row is the first to be cut.
    spans.extend(suite::agent_suffix(app, agent.id));
    // NS-70: the engine, of every agent, after the state and the mark of the jail (which must
    // never be cut) and before the date.
    spans.push(Span::raw(format!("  {}", agent.engine().label())));
    let date = short_date(&agent.opened_at);
    spans.push(Span::raw(format!(
        "  {}",
        date.strip_suffix(" UTC").unwrap_or(&date)
    )));
    (spans, style)
}

/// The tree (NS-38): two spaces a level, `▾` open, `▸` closed, two spaces on a leaf, then the
/// icon of a module or a project (NS-73), and the label of the node; `● saída nova` at the end of
/// a closed node with a marked agent below. The title says the filters on (` (com ocultos) (só
/// ativos)`: both fit in the 40 columns).
fn draw_tree(frame: &mut Frame, app: &App, area: Rect) {
    let (show_hidden, only_active) = app.filters();
    let mut title = " Navegação".to_string();
    if show_hidden {
        title.push_str(" (com ocultos)");
    }
    if only_active {
        title.push_str(" (só ativos)");
    }
    title.push(' ');
    let content = left_column(frame, app, area, title);
    let items: Vec<ListItem> = app
        .visible()
        .iter()
        .map(|row| {
            let (prefix, mut text, style) = tree_row(app, row);
            // NS-55: what does not fit scrolls on the selected row and ends in `…` on the
            // others; the prefix stays (D1).
            let room = tree_available(content, &prefix);
            let overflow = marquee::width(&text).saturating_sub(room);
            if overflow > 0 {
                text = if row.id == app.selected() {
                    marquee::window(&text, app.marquee_offset(row.id, overflow), room)
                } else {
                    marquee::ellipsize(&text, room)
                };
            }
            let mut spans = vec![Span::raw(prefix)];
            spans.extend(text);
            ListItem::new(Line::from(spans)).style(style)
        })
        .collect();
    let selected = app
        .visible()
        .iter()
        .position(|row| row.id == app.selected());
    let list = List::new(items)
        .highlight_symbol(HIGHLIGHT_SYMBOL)
        .highlight_style(selected_style());
    let mut state = ListState::default().with_selected(selected);
    frame.render_stateful_widget(list, content, &mut state);
}

/// The columns left for the text of a row of the tree with `prefix` in `content` (the area of
/// the tree inside the column, `left_column`): its width without the highlight symbol and the
/// prefix (NS-55, D2).
fn tree_available(content: Rect, prefix: &str) -> usize {
    usize::from(content.width)
        .saturating_sub(Span::raw(HIGHLIGHT_SYMBOL).width())
        .saturating_sub(Span::raw(prefix).width())
}

/// How many columns of the text of the selected row of the tree do not fit on a screen of
/// `area` (NS-55): what its marquee scrolls, for the loop to give the App
/// (`App::tick_marquee`) before each draw. The same count the drawing makes (`layout`, the
/// block and the cat of the column, `tree_row`, `tree_available`); 0 on the settings and
/// without the selected row on the tree.
pub fn marquee_overflow(app: &App, area: Rect) -> usize {
    if app.screen != Screen::Tree {
        return 0;
    }
    let content = content_area(list_block(app).inner(layout(app, area).list));
    app.visible()
        .iter()
        .find(|row| row.id == app.selected())
        .map_or(0, |row| {
            let (prefix, text, _) = tree_row(app, row);
            marquee::width(&text).saturating_sub(tree_available(content, &prefix))
        })
}

/// One row of the tree: its prefix (the indent of its depth, the arrow, `▾ `/`▸ `/`  `, and the
/// icon of a module or a project and a blank, NS-73: it stays as the arrow while the name
/// scrolls), its text (the label of the node and, on a closed node with a marked agent below it,
/// the mark `  ● saída nova`) and the style of the whole row. The drawing and the count of what
/// does not fit (NS-55) both take the row from here.
fn tree_row(app: &App, row: &Visible) -> (String, Vec<Span<'static>>, Style) {
    let (mut text, style) = node_spans(app, row);
    let arrow = match (row.expandable, row.open) {
        (true, true) => "▾ ",
        (true, false) => "▸ ",
        (false, _) => "  ",
    };
    let mut prefix = format!("{}{arrow}", "  ".repeat(usize::from(row.depth)));
    if let Some(icon) = node_icon(row.id) {
        prefix.push_str(icon);
        prefix.push(' ');
    }
    if row.unseen_below {
        text.push(Span::raw("  ● saída nova"));
    }
    (prefix, text, style)
}

/// The icon of a node on the tree (NS-73, D2): by its kind, so the `?` of a project gone from the
/// App keeps it; none on an epic, a ticket or an agent.
fn node_icon(id: NodeId) -> Option<&'static str> {
    match id {
        NodeId::Module(_) => Some(MODULE_ICON),
        NodeId::Project(_) => Some(PROJECT_ICON),
        NodeId::Epic(_) | NodeId::Ticket(_) | NodeId::Agent(_) | NodeId::ReviewChecks(_) => None,
    }
}

/// The label of a visible row and its style; the name of the module and of a project in bold
/// (NS-73).
fn node_spans(app: &App, row: &Visible) -> (Vec<Span<'static>>, Style) {
    let none = || (vec![Span::raw("?")], Style::new());
    match row.id {
        NodeId::Module(module) => (
            vec![Span::styled(
                module.name(),
                Style::new().add_modifier(Modifier::BOLD),
            )],
            Style::new(),
        ),
        NodeId::Project(id) => app.project_row(id).map_or_else(none, project_spans),
        NodeId::Epic(id) => app.epic(id).map_or_else(none, epic_spans),
        NodeId::Ticket(id) => app.ticket(id).map_or_else(none, ticket_spans),
        NodeId::Agent(id) => app
            .agent_record(id)
            .map_or_else(none, |agent| agent_spans(app, agent)),
        NodeId::ReviewChecks(run) => app
            .check_node(run)
            .map_or_else(none, |node| suite::check_spans(app, node)),
    }
}

/// The panel on the right of a node that is not a live agent (NS-38): the module, a project,
/// a ticket, or an agent not live; `Nenhum agente ativo.` under the filter without agents. The
/// focus is never on it (`pane_block(false)`).
fn draw_node_panel(frame: &mut Frame, app: &App, area: Rect) {
    let block = pane_block(false);
    let paragraph = |frame: &mut Frame, title: String, lines: Vec<Line<'static>>| {
        frame.render_widget(
            Paragraph::new(lines)
                .block(block.clone().title(title))
                .wrap(Wrap { trim: false }),
            area,
        );
    };
    let (_, only_active) = app.filters();
    match app.selected() {
        NodeId::Module(module) if only_active && app.agents().is_empty() => paragraph(
            frame,
            format!(" {} ", module.name()),
            vec![Line::from("Nenhum agente ativo.")],
        ),
        NodeId::Module(module) => {
            let rows = app.project_rows();
            let lines = if rows.is_empty() {
                vec![Line::from(
                    "Nenhum projeto cadastrado. Pressione a para adicionar.",
                )]
            } else {
                let unavailable = rows
                    .iter()
                    .filter(|row| projects::unavailable_text(row.availability).is_some())
                    .count();
                let mut projects = format!("Projetos: {}", rows.len());
                if unavailable > 0 {
                    projects.push_str(&format!(" ({unavailable} indisponíveis)"));
                }
                vec![
                    Line::from(projects),
                    Line::from(format!("Agentes vivos neste nick: {}", app.agents().len())),
                ]
            };
            paragraph(frame, format!(" {} ", module.name()), lines);
        }
        NodeId::Project(id) => {
            let Some(row) = app.project_row(id) else {
                frame.render_widget(block, area);
                return;
            };
            let tickets = app.project_tickets(id);
            let hidden = tickets.iter().filter(|t| t.hidden_at.is_some()).count();
            let situation = projects::unavailable_text(row.availability).unwrap_or("disponível");
            let mut count = format!("Tickets: {}", tickets.len());
            if hidden > 0 {
                count.push_str(&format!(" ({hidden} ocultos)"));
            }
            let mut lines = vec![
                Line::from(format!(
                    "Caminho: {}",
                    printable(&row.project.path.to_string_lossy())
                )),
                Line::from(format!("Situação: {situation}")),
            ];
            // NS-82: the keys its config lacks, in red, and the key that adds them.
            if !row.missing.is_empty() {
                lines.push(Line::styled(
                    format!(
                        "Configuração desatualizada: faltam {}. Tecla c: atualizar.",
                        row.missing.join(", ")
                    ),
                    Style::new().fg(Color::Red),
                ));
            }
            // NS-94, D14: the cleanup of the instructions due, in red, and the key.
            if let Some(alert) = &row.instructions_alert {
                lines.push(Line::styled(
                    format!("Limpeza das instruções pendente: {alert} Tecla i."),
                    Style::new().fg(Color::Red),
                ));
            }
            lines.push(Line::from(count));
            if tickets.is_empty() {
                lines.push(Line::from(""));
                lines.push(Line::from(
                    "Nenhum ticket neste projeto. Pressione a para criar.",
                ));
            }
            paragraph(
                frame,
                format!(" Projeto {} ", printable(&row.project.name)),
                lines,
            );
        }
        NodeId::Epic(_) => match app.epic_detail.as_ref() {
            Some(detail) => paragraph(
                frame,
                format!(" Épico {} ", printable(&detail.epic.key)),
                epic_lines(detail),
            ),
            None => frame.render_widget(block, area),
        },
        NodeId::Ticket(_) => match app.ticket_detail.as_ref() {
            Some(detail) => {
                let epic = detail.ticket.epic_id.and_then(|id| app.epic(id));
                let suite = suite::ticket_line(app, detail);
                draw_ticket_detail(frame, detail, epic, block, area, &app.usage, suite);
            }
            None => frame.render_widget(block, area),
        },
        // NS-96: the round of a Review, in the place of its terminal or of its data.
        NodeId::Agent(id) if let Some(node) = app.round_panel(id) => {
            let inner = block.inner(area);
            let lines = suite::check_lines(app, node, inner.width, inner.height);
            paragraph(frame, " Suíte da nova rodada ".to_string(), lines);
        }
        NodeId::Agent(id) => {
            let Some(agent) = app.agent_record(id) else {
                frame.render_widget(block, area);
                return;
            };
            let run = app.run_settings.get(&id);
            let setting = |value: Option<&str>| match value {
                None => "sem registro".into(),
                Some("") => "padrão do motor".into(),
                Some(value) => printable(value),
            };
            let state = agent_state(app, agent);
            let mut lines = vec![
                Line::from(format!("Nome: {}", printable(&agent.name))),
                Line::from(format!(
                    "Etapa: {}",
                    printable(&tickets::stage_label(&agent.stage))
                )),
                // NS-70: the engine of the agent.
                Line::from(format!("Motor: {}", agent.engine().label())),
                Line::from(format!(
                    "Modelo: {}",
                    setting(run.map(|a| a.model.as_str()))
                )),
                Line::from(format!(
                    "Esforço: {}",
                    setting(run.map(|a| a.effort.as_str()))
                )),
                Line::from(match AgentState::from_key(&agent.state) {
                    None if app.agent(agent.id).is_none() => {
                        format!("Estado: desconhecido ({})", printable(&agent.state))
                    }
                    _ => format!("Estado: {state}"),
                }),
                Line::from(format!("Aberto em: {}", short_date(&agent.opened_at))),
                // NS-50: the session a resume uses; the one of the opening (the key of its lock)
                // only when the resume follows another session.
                Line::from(format!("Sessão: {}", printable(agent.effective_session()))),
            ];
            if let Some(label) = app.variant_labels.get(&id) {
                lines.insert(5, Line::from(format!("Variante: {}", printable(label))));
            }
            if agent.resume_session_id.is_some() {
                lines.push(Line::from(format!(
                    "Sessão na abertura: {}",
                    printable(&agent.session_id)
                )));
            }
            // The ID it was opened with, when it is not the one of its ticket now (NS-39: the
            // resume tells it the new folder), or unknown (before the NS-39, a name without it).
            let now = match agent.owner {
                Owner::Ticket(id) => app.ticket(id).map(|ticket| ticket.key.as_str()),
                Owner::Epic(id) => app.epic(id).map(|epic| epic.key.as_str()),
            };
            match agents::opened_key(agent) {
                None => lines.push(Line::from("ID na abertura: desconhecido")),
                Some(key) if Some(key.as_str()) != now => {
                    lines.push(Line::from(format!("ID na abertura: {}", printable(&key))));
                }
                Some(_) => {}
            }
            // Archived, or active in another nick: its keys are not of the suite.
            if let Some(node) = app.agent_checks(id) {
                lines.push(suite::agent_line(app, node));
            }
            lines.push(Line::from(""));
            if let Some(m) = app.usage.motors.get(&agent.engine) {
                lines.push(Line::from(compact_usage(&m.total)));
                lines.push(Line::from(format!(
                    "Maior contexto · {}",
                    metric(m.total.peak)
                )));
            }
            lines.push(Line::from(agent_panel_hint(AgentState::from_key(
                &agent.state,
            ))));
            paragraph(frame, " Agente ".to_string(), lines);
        }
        NodeId::ReviewChecks(run) => {
            let Some(node) = app.check_node(run) else {
                frame.render_widget(block, area);
                return;
            };
            let inner = block.inner(area);
            let lines = suite::check_lines(app, node, inner.width, inner.height);
            paragraph(frame, " Suíte antes do Review ".to_string(), lines);
        }
    }
}

/// The last line of the panel of an agent not live (NS-39): what can be done with it by its
/// `state`. It cites keys of the tree out of the help line, an exception of the table of the
/// NS-59 (docs/regras/tui.md): a test checks each key it cites against `bindings::BINDINGS`.
fn agent_panel_hint(state: Option<AgentState>) -> &'static str {
    match state {
        Some(AgentState::Active) => "Ativo em outro nick: feche-o lá para retomar aqui.",
        Some(AgentState::Archived) => "o desarquivar",
        Some(AgentState::Stopped) => "r retomar esta conversa · o arquivar",
        None => "Este nick não conhece o estado deste agente: nada a fazer aqui.",
    }
}

/// The lines of the panel of an epic (NS-40): the epic and its marks, its folder and its plan, how
/// many tickets it has, and that its agents are only of PO and Tech Leader. No stage, no history
/// and no `m`: an epic has no stage.
fn epic_lines(detail: &EpicDetail) -> Vec<Line<'static>> {
    let epic = &detail.epic;
    let mut head = vec![Span::raw(format!(
        "Épico {} — {}",
        printable(&epic.key),
        printable(&epic.title)
    ))];
    if epic.is_provisional {
        head.push(Span::raw("  [provisório]"));
    }
    if epic.done_at.is_some() {
        head.push(Span::raw("  [concluído]"));
    }
    if epic.hidden_at.is_some() {
        head.push(Span::raw("  [oculto]"));
    }
    // NS-54: open or done, with when.
    let state = match &epic.done_at {
        Some(at) => format!("Estado: concluído em {}", short_date(at)),
        None => "Estado: aberto".to_string(),
    };
    let exists = if detail.artifacts.plan {
        "(existe)"
    } else {
        "(não existe)"
    };
    let mut tickets = format!("Tickets: {}", detail.tickets);
    if detail.hidden_tickets > 0 {
        tickets.push_str(&format!(
            " ({})",
            count_of(detail.hidden_tickets, "oculto", "ocultos")
        ));
    }
    let mut lines = vec![
        Line::from(head),
        Line::from(format!("Pasta: {}", printable(&docs::dir_text(&epic.key)))),
    ];
    // NS-53: its Jira link, when it has one (printable: the base comes from a file another team
    // may edit).
    if let Some(link) = &detail.jira_link {
        lines.push(Line::from(format!("Jira: {}", printable(link))));
    }
    lines.extend([
        Line::from(format!(
            "Plano {exists}:  {}",
            printable(&docs::plan_path(&epic.key))
        )),
        Line::from(tickets),
        Line::from(state),
        Line::from(""),
        Line::from("Agentes do épico: só PO e Tech Leader."),
    ]);
    lines
}

/// The panel of a ticket (the ticket screen of the NS-36, without its agents, which are on the
/// tree since the NS-38): the ticket, its stage and its artifacts on top; then the history of
/// the stage with the rest of the height (the newest when it does not fit, with how many older
/// ones are left out).
/// Since the NS-40 it says the epic of the ticket, when it has one, and since the NS-53 its Jira
/// link, when it has one.
fn draw_ticket_detail(
    frame: &mut Frame,
    detail: &TicketDetail,
    epic: Option<&Epic>,
    block: Block<'static>,
    area: Rect,
    usage: &crate::usage::Report,
    suite: Option<Line<'static>>,
) {
    let ticket = &detail.ticket;
    let block = block.title(format!(" Ticket {} ", printable(&ticket.key)));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let mut head = vec![Span::raw(format!(
        "{}  {}",
        printable(&ticket.key),
        printable(&ticket.title)
    ))];
    if ticket.is_provisional {
        head.push(Span::raw("  [provisório]"));
    }
    if ticket.hidden_at.is_some() {
        head.push(Span::raw("  [oculto]"));
    }
    let stage = stage_span(&ticket.stage, false);
    let exists = |there: bool| if there { "(existe)" } else { "(não existe)" };
    let mut top = vec![Line::from(head)];
    if let Some(epic) = epic {
        top.push(Line::from(format!(
            "Épico: {} — {}",
            printable(&epic.key),
            printable(&epic.title)
        )));
    }
    // NS-53: its Jira link, when it has one (printable: the base comes from a file another team
    // may edit).
    if let Some(link) = &detail.jira_link {
        top.push(Line::from(format!("Jira: {}", printable(link))));
    }
    top.extend([
        Line::from(vec![Span::raw("Etapa atual: "), stage]),
        // The state before the path (review of the NS-36, P3.1): the end of a line is cut.
        Line::from(format!(
            "Plano {}:  {}",
            exists(detail.artifacts.plan),
            printable(&docs::plan_path(&ticket.key))
        )),
        Line::from(format!(
            "Review {}:  {}",
            exists(detail.artifacts.review),
            printable(&docs::review_path(&ticket.key))
        )),
    ]);
    top.extend(suite);
    for (key, m) in &usage.motors {
        top.push(Line::from(format!(
            "{} · {}",
            motor_label(key),
            compact_usage(&m.total)
        )));
    }
    top.extend(
        quality_panel(usage, inner.width)
            .into_iter()
            .map(Line::from),
    );
    let top_rows = u16::try_from(top.len())
        .unwrap_or(u16::MAX)
        .min(inner.height);
    frame.render_widget(
        Paragraph::new(top),
        Rect {
            height: top_rows,
            ..inner
        },
    );
    let history_area = Rect {
        y: inner.y + top_rows,
        height: inner.height - top_rows,
        ..inner
    };
    let mut history = vec![Line::from("Histórico de etapas")];
    if detail.changes.is_empty() {
        // With no change, the stage it started in is the current one (NS-45).
        history.push(Line::from(format!(
            "Nenhuma mudança: o ticket começou em {}.",
            printable(&tickets::stage_label(&ticket.stage))
        )));
    } else {
        let slots = usize::from(history_area.height.saturating_sub(1));
        let changes = &detail.changes[..];
        // NS-61, D10: the cut counts rows (a rejection takes two, with its reason), and keeps the
        // newest changes whole, with a row for the count of the older ones on top.
        let rows = |change: &StageChangeRow| 1 + usize::from(change.reason.is_some());
        let mut shown = changes;
        if changes.iter().map(rows).sum::<usize>() > slots {
            let room = slots.saturating_sub(1);
            let mut used = 0;
            let keep = changes
                .iter()
                .rev()
                .take_while(|change| {
                    used += rows(change);
                    used <= room
                })
                .count();
            let older = changes.len() - keep;
            history.push(Line::from(format!("(+{older} mudanças mais antigas)")));
            shown = &changes[older..];
        }
        for change in shown {
            // The source at the end (NS-45): the date and the stages are not cut at 40 columns.
            history.push(Line::from(format!(
                "  {}  {} → {}  ({})",
                short_date(&change.changed_at),
                printable(&tickets::stage_label(&change.from_stage)),
                printable(&tickets::stage_label(&change.to_stage)),
                printable(&tickets::source_label(&change.source))
            )));
            // NS-61, D10: the reason of a rejection on its own line, right below (the cut at 40
            // columns takes the end of the reason, not the date nor the stages).
            if let Some(reason) = &change.reason {
                history.push(Line::from(format!("    Motivo: {}", printable(reason))));
            }
        }
    }
    frame.render_widget(Paragraph::new(history), history_area);
}

/// How many rows `lines` take wrapped at `width` (an estimate that never falls short by much:
/// each line counts its characters, plus one row of slack for word breaks).
fn wrapped_rows(lines: &[Line], width: u16) -> u16 {
    let width = usize::from(width.max(1));
    lines
        .iter()
        .map(|line| {
            let chars = line.width();
            if chars == 0 {
                1
            } else {
                chars.div_ceil(width) + usize::from(chars > width)
            }
        })
        .sum::<usize>()
        .try_into()
        .unwrap_or(u16::MAX)
}

/// The width of a dialog box inside `area`: as wide as the area allows, up to 90.
fn dialog_width(area: Rect) -> u16 {
    area.width.saturating_sub(4).min(90)
}

/// The end of `typed` that fits in `width` columns with the cursor after it: the whole text
/// when it fits, or "…" and its last characters (the typing point is what matters).
fn input_tail(typed: &str, width: u16) -> String {
    let room = usize::from(width.saturating_sub(1));
    let count = typed.chars().count();
    if count <= room {
        return typed.to_string();
    }
    let keep = room.saturating_sub(1);
    let tail: String = typed.chars().skip(count - keep).collect();
    format!("…{tail}")
}

/// A centered box inside `area` that fits `lines`, `dialog_width` wide.
fn dialog_area(area: Rect, lines: &[Line]) -> Rect {
    let width = dialog_width(area);
    let height = (wrapped_rows(lines, width.saturating_sub(2)) + 2).min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

/// The removal question, with what goes with the project: its agents live in this nick, which
/// are ended (NS-38), its tickets (plan D7 of NS-32) and its agent records, the ended ones too
/// (NS-38). Since the NS-40 its epics too, in a sentence of their own, only when it has any.
/// Without any of them it is the text of the NS-31, byte for byte.
fn removal_question(
    name: &str,
    path: &str,
    tickets: i64,
    agents: i64,
    live: i64,
    epics: i64,
) -> String {
    let ended = match live {
        0 => String::new(),
        1 => "O agente vivo dele neste nick será encerrado. ".to_string(),
        n => format!("Os {n} agentes vivos dele neste nick serão encerrados. "),
    };
    let tickets = match tickets {
        0 => String::new(),
        1 => "O ticket dele será apagado do banco. ".to_string(),
        n => format!("Os {n} tickets dele (inclusive os ocultos) serão apagados do banco. "),
    };
    let epics = match epics {
        0 => String::new(),
        1 => "O épico dele será apagado do banco. ".to_string(),
        n => format!("Os {n} épicos dele (inclusive os ocultos) serão apagados do banco. "),
    };
    let records = match agents {
        0 => String::new(),
        1 => "O agente registrado dele será apagado do banco. ".to_string(),
        n => format!(
            "Os {n} agentes registrados dele (inclusive os parados e os arquivados) serão apagados \
             do banco. "
        ),
    };
    let goes = format!("{ended}{tickets}{epics}{records}");
    format!(
        "Remover o projeto {name} ({path}) do nick? Os arquivos do projeto não são tocados. \
         {goes}(s/N)"
    )
}

/// The question of quitting with agents running: how many, and of which projects (no repeats,
/// in the order they were opened).
fn quit_question(app: &App) -> String {
    let mut projects: Vec<String> = Vec::new();
    for agent in app.agents() {
        let name = printable(&agent.project);
        if !projects.contains(&name) {
            projects.push(name);
        }
    }
    let projects = projects.join(", ");
    match app.agents().len() {
        1 => format!("Há 1 agente ativo ({projects}). Encerrar e sair? (s/N)"),
        n => format!("Há {n} agentes ativos ({projects}). Encerrar todos e sair? (s/N)"),
    }
}

/// The first line of "Abrir agente": `Ticket <ID> — <título>` or, of an epic (NS-40), `Épico <ID>
/// — <título>`.
fn holder_line(holder: &Holder) -> String {
    let noun = match holder.owner {
        Owner::Ticket(_) => "Ticket",
        Owner::Epic(_) => "Épico",
    };
    format!(
        "{noun} {} — {}",
        printable(&holder.key),
        printable(&holder.title)
    )
}

/// NS-70: the warning of the step Motor when the ticket or the epic already has an agent of the
/// stage of the type (any engine, any state): the new one starts from the files, not from the
/// conversation of the one before.
fn sibling_warning(holder: &Holder) -> String {
    let noun = match holder.owner {
        Owner::Ticket(_) => "ticket",
        Owner::Epic(_) => "épico",
    };
    format!(
        "Aviso: já existe um agente desta etapa neste {noun}. O novo começa dos arquivos do \
         {noun} (o plano e o review), sem a conversa do anterior."
    )
}

/// NS-70: the warning of the step Motor, with Codex selected, when the project has a `.codex/`
/// folder: the nick never trusts it, the operator decides when codex asks.
pub const CODEX_DIR_WARNING: &str = "Aviso: este projeto tem uma pasta .codex/. Se você confiar \
     nela quando o Codex perguntar, a configuração e os hooks dela passam a valer.";

/// The two lines of the choice of the session (NS-62, D1), in the order of their index.
pub const SESSION_CHOICES: [&str; 2] = ["Sessão nova", "Vincular sessão existente"];

/// The question of the link of a conversation changed `age` seconds ago (NS-62, D11).
fn link_in_use_question(session: &str, age: u64, engine: crate::agents::Engine) -> String {
    let program = engine.key();
    format!(
        "A conversa {} mudou há {age} s. Ela pode estar aberta num {program} fora do nick, e dois \
         {program} na mesma sessão podem estragar a conversa. Abrir mesmo assim? (s/N)",
        printable(session)
    )
}

/// One line of a list to choose from (`MoveTicket`, `ChooseType`, `ChooseSession`,
/// `ChooseTicketStage`): `> ` and the label in reverse video when it is the selected one, two
/// spaces and the label otherwise.
fn choice_line(label: impl Into<String>, selected: bool) -> Line<'static> {
    let label = label.into();
    if selected {
        Line::from(vec![
            Span::raw("> "),
            Span::styled(label, Style::new().add_modifier(Modifier::REVERSED)),
        ])
    } else {
        Line::from(format!("  {label}"))
    }
}

/// The lines of a dialog with a one-line text field: the `header`, a blank line, the `label` and
/// `typed` (the field already cut to the box), with the cursor after it.
fn text_field_lines(
    header: String,
    label: String,
    typed: String,
) -> (Vec<Line<'static>>, Option<(u16, usize)>) {
    let cursor = typed.chars().count();
    (
        vec![
            Line::from(header),
            Line::from(""),
            Line::from(label),
            Line::from(typed),
        ],
        Some((3, cursor)),
    )
}

/// The lines of the dialog of the title of a ticket or of an epic (review of the NS-40, P2.1: one
/// drawing for both).
fn title_lines(key: &str, typed: String) -> (Vec<Line<'static>>, Option<(u16, usize)>) {
    text_field_lines(format!("ID: {}", printable(key)), "Título:".into(), typed)
}

/// The lines of the dialog of the new ID of a ticket or of an epic (`noun`).
fn id_lines(key: &str, noun: &str, typed: String) -> (Vec<Line<'static>>, Option<(u16, usize)>) {
    text_field_lines(
        format!("ID atual: {}", printable(key)),
        format!("Novo ID do {noun} (ex: SC-123):"),
        typed,
    )
}

/// The lines of the dialog of the reason of a rejection (NS-61, D4).
fn reason_lines(ticket: &Ticket, typed: String) -> (Vec<Line<'static>>, Option<(u16, usize)>) {
    text_field_lines(
        format!(
            "Ticket {} — {}",
            printable(&ticket.key),
            printable(&ticket.title)
        ),
        format!(
            "Motivo da rejeição (até {} caracteres):",
            tickets::REJECT_REASON_MAX
        ),
        typed,
    )
}

/// The confirmation of rejecting `ticket` (NS-61, D4): the stage it leaves and the `reason`, then,
/// with `live` agents of it in this nick, the warning of which ones the rejection ends.
fn rejection_lines(
    ticket: &Ticket,
    reason: Option<&str>,
    live: &[(i64, String)],
) -> Vec<Line<'static>> {
    let mut lines = vec![Line::from(format!(
        "Rejeitar o ticket {} (de {})? Motivo: {} (s/N)",
        printable(&ticket.key),
        printable(&tickets::stage_label(&ticket.stage)),
        printable(reason.unwrap_or_default())
    ))];
    let warning = match live {
        [] => None,
        [(_, name)] => Some(format!(
            "Aviso: o agente {} será encerrado.",
            printable(name)
        )),
        _ => Some(format!(
            "Aviso: {} agentes vivos deste ticket serão encerrados: {}.",
            live.len(),
            live.iter()
                .map(|(_, name)| printable(name))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    };
    if let Some(warning) = warning {
        lines.extend([Line::from(""), Line::from(warning)]);
    }
    lines
}

/// The question of the new ID of a ticket or of an epic (`whose`: `o ticket`, `o épico`, what the
/// Jira does not follow), and whether its folder will be renamed.
fn confirm_id_lines(key: &str, whose: &str, new: &str, moves: bool) -> Vec<Line<'static>> {
    let folder = if moves {
        format!(
            " A pasta {} será renomeada para {}.",
            printable(&docs::dir_text(key)),
            printable(&docs::dir_text(new))
        )
    } else {
        String::new()
    };
    vec![Line::from(format!(
        "Trocar o ID {} por {}?{folder} A branch do git, {whose} no Jira e os agentes já \
         registrados não mudam. (s/N)",
        printable(key),
        printable(new)
    ))]
}

fn draw_dialog(frame: &mut Frame, app: &App, dialog: &Dialog, area: Rect) {
    // One-line fields, scrolled to the end (no wrap), so the cursor always shows.
    let inner_width = dialog_width(area).saturating_sub(2);
    let field = |input: &str| input_tail(&printable(input), inner_width);
    // The cursor is (row inside the box, column), after the text of the focused field.
    let (title, lines, cursor) = match dialog {
        Dialog::Config(form) => {
            // The rows inside the box: the body less its borders and a row of margin above and
            // below, so the panes stay framed behind it (it scrolls instead).
            let budget = usize::from(area.height.saturating_sub(4));
            let (lines, cursor) = config_form_lines(form, inner_width, budget);
            let title = match form.mode {
                ConfigMode::Create => " Criar configuração ",
                ConfigMode::Edit => " Editar configuração ",
                ConfigMode::Update => " Atualizar configuração ",
            };
            (title, lines, cursor)
        }
        Dialog::AddPath { input } => {
            let typed = field(input);
            let cursor = typed.chars().count();
            (
                " Adicionar projeto ",
                vec![
                    Line::from("Caminho da pasta do projeto:"),
                    Line::from(typed),
                ],
                Some((1, cursor)),
            )
        }
        Dialog::NewTicket {
            item,
            title,
            jira_id,
            focus,
            ..
        } => {
            let label = |text: &'static str, mine: TicketField| {
                if *focus == mine {
                    Line::styled(text, Style::new().add_modifier(Modifier::BOLD))
                } else {
                    Line::from(text)
                }
            };
            let (title, jira_id) = (field(title), field(jira_id));
            let cursor = match focus {
                TicketField::Title => (1, title.chars().count()),
                TicketField::JiraId => (4, jira_id.chars().count()),
            };
            (
                match item {
                    NewItem::Ticket { .. } => " Novo ticket ",
                    NewItem::Epic => " Novo épico ",
                },
                vec![
                    label("Título:", TicketField::Title),
                    Line::from(title),
                    Line::from(""),
                    label(
                        "ID do Jira (opcional; vazio gera um ID provisório):",
                        TicketField::JiraId,
                    ),
                    Line::from(jira_id),
                ],
                Some(cursor),
            )
        }
        Dialog::EditTitle { ticket, input } => {
            let (lines, cursor) = title_lines(&ticket.key, field(input));
            (" Editar título ", lines, cursor)
        }
        Dialog::ConfirmHide { ticket } => (
            " Ocultar ticket ",
            vec![Line::from(format!(
                "Ocultar o ticket {} — {}? Ele continua no banco e pode ser restaurado. (s/N)",
                printable(&ticket.key),
                printable(&ticket.title)
            ))],
            None,
        ),
        Dialog::EditEpicTitle { epic, input } => {
            let (lines, cursor) = title_lines(&epic.key, field(input));
            (" Editar título do épico ", lines, cursor)
        }
        Dialog::ConfirmHideEpic { epic, tickets } => (
            " Ocultar épico ",
            vec![Line::from(format!(
                "Ocultar o épico {}? O ramo inteiro ({}) sai da árvore e volta com f. (s/N)",
                printable(&epic.key),
                count_of(*tickets, "ticket", "tickets")
            ))],
            None,
        ),
        Dialog::EditEpicId { epic, input } => {
            let (lines, cursor) = id_lines(&epic.key, "épico", field(input));
            (" Editar ID do épico ", lines, cursor)
        }
        Dialog::ConfirmEditEpicId { epic, new, moves } => (
            " Editar ID do épico ",
            confirm_id_lines(&epic.key, "o épico", new, *moves),
            None,
        ),
        Dialog::ProjectReads {
            project,
            choices,
            index,
        } => {
            let mut lines = vec![Line::from(format!(
                "Projetos que {} pode ler",
                printable(&project.name)
            ))];
            for (i, (p, on)) in choices.iter().enumerate() {
                lines.push(choice_line(
                    format!(
                        "[{}] {} ({})",
                        if *on { "x" } else { " " },
                        printable(&p.name),
                        printable(&p.path.display().to_string())
                    ),
                    i == *index,
                ));
            }
            // Keep the selected project visible even when earlier paths wrap.
            let width = dialog_width(area).saturating_sub(2);
            let height = area.height.saturating_sub(2);
            let mut rows = 0u16;
            for i in (0..=index + 1).rev() {
                rows = rows.saturating_add(wrapped_rows(&lines[i..=i], width));
                if rows > height {
                    lines.drain(..(i + 1).min(index + 1));
                    break;
                }
            }
            (" Leitura na jail ", lines, None)
        }
        Dialog::ConfirmProjectRead { project, other } => {
            let a = printable(&project.name);
            let b = printable(&other.name);
            (
                " Leitura na jail ",
                vec![Line::from(format!(
                    "Ligar {b} à jail de {a}? Os agentes de {a} vão LER todo o {b}, inclusive segredos (ex: .env, *.tfstate, *.tfvars). Somente leitura nesta máquina, para todas as etapas e os dois motores. (s/N)"
                ))],
                None,
            )
        }
        Dialog::ProjectInstructions(view) => {
            // The rows inside the box, as in the config form.
            let budget = usize::from(area.height.saturating_sub(4));
            (
                " Instruções do projeto ",
                instructions_lines(view, inner_width, budget),
                None,
            )
        }
        Dialog::ConfirmAdoptInstructions {
            project, labels, ..
        } => {
            let mut lines = vec![Line::from(format!(
                "Criar no projeto {}:",
                printable(&project.name)
            ))];
            lines.extend(labels.iter().map(|label| Line::from(format!("- {label}"))));
            lines.push(Line::from(""));
            lines.push(Line::from(
                "Nenhum arquivo existente é sobrescrito. Criar? (s/N)",
            ));
            (" Instruções do projeto ", lines, None)
        }
        Dialog::ConfirmMigrationTicket {
            project,
            kind: crate::tickets::InstructionKind::Migration,
        } => (
            " Instruções do projeto ",
            vec![Line::from(format!(
                "Criar o ticket de migração das instruções de {}? É um ticket comum (Tech Leader → \
                 Dev → Review) marcado: a IA migra o texto pelo padrão do nick, gravado na \
                 pasta do ticket, e gasta tokens; aprove o regras-revisao.md antes de o texto \
                 antigo ser apagado. No Concluído, o nick confere as instruções e registra a \
                 limpeza só se a conferência passar. (s/N)",
                printable(&project.name)
            ))],
            None,
        ),
        Dialog::ConfirmMigrationTicket {
            project,
            kind: crate::tickets::InstructionKind::Cleanup,
        } => (
            " Instruções do projeto ",
            vec![Line::from(format!(
                "Criar o ticket de limpeza das instruções de {}? É um ticket comum (Tech Leader → \
                 Dev → Review) marcado: a IA revê as instruções pelo padrão do nick e pela \
                 validação de agora, gravada na pasta do ticket, e gasta tokens; aprove o \
                 regras-revisao.md antes de qualquer arquivo mudar. No Concluído, o nick valida \
                 de novo e registra a limpeza só se a conferência passar. (s/N)",
                printable(&project.name)
            ))],
            None,
        ),
        Dialog::MoveTicket {
            ticket,
            choices,
            index,
        } => {
            let mut lines = vec![
                Line::from(format!(
                    "Ticket {} — {}",
                    printable(&ticket.key),
                    printable(&ticket.title)
                )),
                Line::from(""),
                Line::from("Para qual épico?"),
            ];
            for (i, choice) in choices.iter().enumerate() {
                let current = if choice.as_ref().map(|e| e.id) == ticket.epic_id {
                    " (atual)"
                } else {
                    ""
                };
                let label = match choice {
                    None => format!("Sem épico{current}"),
                    Some(epic) => format!(
                        "{} — {}{current}",
                        printable(&epic.key),
                        printable(&epic.title)
                    ),
                };
                lines.push(choice_line(label, i == *index));
            }
            (" Mover ticket ", lines, None)
        }
        Dialog::NeedsConfig { dir, focus } => {
            let button = |label: &'static str, button: Button| {
                let style = if *focus == button {
                    Style::new().add_modifier(Modifier::REVERSED)
                } else {
                    Style::new()
                };
                Span::styled(label, style)
            };
            let mut lines = vec![
                Line::from("Esta pasta não tem a configuração do nick."),
                Line::from(""),
                Line::from(printable(&projects::config_file(dir).to_string_lossy())),
                Line::from(""),
            ];
            lines.push(Line::from(vec![
                button("[ Criar configuração ]", Button::CreateConfig),
                Span::raw("   "),
                button("[ Cancelar ]", Button::Cancel),
            ]));
            (" Configuração do nick ", lines, None)
        }
        Dialog::ChooseRole {
            holder,
            types,
            index,
            ..
        } => {
            let mut lines = vec![
                Line::from(holder_line(holder)),
                Line::from(""),
                Line::from("Qual papel você quer acionar?"),
            ];
            for (i, role) in stages::roles(types).into_iter().enumerate() {
                lines.push(choice_line(stages::role_label(role), i == *index));
            }
            (" Abrir agente ", lines, None)
        }
        Dialog::ChooseType {
            holder,
            types,
            index,
            ..
        } => {
            let mut lines = vec![
                Line::from(holder_line(holder)),
                Line::from(format!("Papel: {}", stages::role_label(types[0].stage()))),
                Line::from(""),
                Line::from("Qual tipo de conversa você quer iniciar?"),
            ];
            for (i, kind) in types.iter().enumerate() {
                lines.push(choice_line(kind.short_label(), i == *index));
            }
            (" Abrir agente ", lines, None)
        }
        Dialog::ChooseEngine {
            engines,
            holder,
            kind,
            index,
            codex_dir,
            sibling,
            suggestion,
            ..
        } => {
            let mut lines = vec![
                Line::from(holder_line(holder)),
                Line::from(format!("Tipo: {}", kind.label())),
                Line::from(""),
            ];
            if let Some(suggestion) = suggestion {
                let width = inner_width.max(1);
                let decision = match &suggestion.reason {
                    Reason::Complexity(_) => {
                        let path = printable(&docs::plan_path(&holder.key));
                        format!("Lida de {path}. A decisão é sua.")
                    }
                    Reason::OppositeOfDev(_) | Reason::NoDev => "A decisão é sua.".into(),
                };
                for text in [suggestion::line(suggestion), decision] {
                    lines.extend(wrap_words(&text, width).into_iter().map(Line::from));
                }
            }
            let target = app
                .engines
                .target(suggestion.as_ref().map(|s| s.engine), &app.deps);
            let absence = app.engines.absence(target, &app.deps);
            if let Some(reason) = &absence {
                let message = match reason {
                    crate::engines::Absence::Disabled => {
                        format!("O {} está desativado nas Configurações.", target.label())
                    }
                    crate::engines::Absence::NotInPath => {
                        format!("O {} não está no PATH.", target.key())
                    }
                };
                lines.extend(
                    wrap_words(&message, inner_width.max(1))
                        .into_iter()
                        .map(Line::from),
                );
            }
            if suggestion.is_some() || absence.is_some() {
                lines.push(Line::from(""));
            }
            lines.push(Line::from("Qual motor vai rodar o agente?"));
            for (i, engine) in engines.iter().enumerate() {
                let label = if suggestion.as_ref().is_some_and(|s| s.engine == *engine) {
                    format!("{} (sugerido)", engine.label())
                } else {
                    engine.label().to_string()
                };
                lines.push(choice_line(label, i == *index));
            }
            let mut warnings = Vec::new();
            if *sibling {
                warnings.push(sibling_warning(holder));
            }
            if *codex_dir && engines.get(*index) == Some(&Engine::Codex) {
                warnings.push(CODEX_DIR_WARNING.to_string());
            }
            for warning in warnings {
                // Wrapped here, as the warning of the plan (NS-36).
                lines.push(Line::from(""));
                for row in wrap_words(&warning, inner_width.max(1)) {
                    lines.push(Line::styled(row, Style::new().fg(Color::Yellow)));
                }
            }
            (" Abrir agente ", lines, None)
        }
        Dialog::VariantDraw {
            form,
            candidates,
            drawn,
            index,
        } => {
            let Dialog::StageForm { kind, engine, .. } = form.as_ref() else {
                return;
            };
            let mut lines = vec![Line::from(format!(
                "Teste de variantes: {} · {}",
                crate::stages::role_label(kind.stage()),
                engine.label()
            ))];
            if *drawn == 0 {
                lines.push(Line::from("Sorteado: padrão"));
            } else {
                let v = &candidates[*drawn - 1];
                let mut parts = vec![];
                if !v.model.is_empty() {
                    parts.push(format!("modelo {}", v.model));
                }
                if !v.effort.is_empty() {
                    parts.push(format!("esforço {}", v.effort));
                }
                if v.templates.contains_key(kind) {
                    parts.push("prompt próprio".into());
                }
                lines.push(Line::from(format!("Sorteada: {}", v.name)));
                if !parts.is_empty() {
                    lines.push(Line::from(parts.join(", ")));
                }
            }
            lines.push(Line::from(format!(
                "Participam: padrão, {}",
                candidates
                    .iter()
                    .map(|v| v.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )));
            if *drawn == 0 {
                lines.push(choice_line("Continuar", true));
            } else {
                lines.push(choice_line("Usar a sorteada", *index == 0));
                lines.push(choice_line("Recusar e usar o padrão", *index == 1));
            }
            (" Abrir agente ", lines, None)
        }
        Dialog::ChooseSession {
            holder,
            kind,
            engine,
            index,
            ..
        } => {
            let mut lines = vec![
                Line::from(holder_line(holder)),
                Line::from(format!("Tipo: {}", kind.label())),
                Line::from(format!("Motor: {}", engine.label())),
                Line::from(""),
            ];
            for (i, choice) in SESSION_CHOICES.iter().enumerate() {
                lines.push(choice_line(*choice, i == *index));
            }
            (" Abrir agente ", lines, None)
        }
        Dialog::LinkSession {
            holder,
            input,
            engine,
            ..
        } => {
            let (mut lines, cursor) = text_field_lines(
                holder_line(holder),
                format!("ID da sessão do {}:", engine.key()),
                field(input),
            );
            lines.push(Line::from(""));
            lines.push(Line::from(match engine {
                crate::agents::Engine::Claude => "O ID aparece no /status do claude.",
                crate::agents::Engine::Codex => {
                    "O ID aparece quando o codex fecha (\"codex resume <id>\")."
                }
            }));
            (" Abrir agente ", lines, cursor)
        }
        Dialog::ConfirmLinkInUse {
            engine,
            holder,
            session,
            age,
            ..
        } => (
            " Abrir agente ",
            vec![
                Line::from(holder_line(holder)),
                Line::from(""),
                Line::from(link_in_use_question(session, *age, *engine)),
            ],
            None,
        ),
        Dialog::StageForm {
            holder,
            kind,
            values,
            focus,
            plan_missing,
            ..
        } => {
            let mut lines = vec![
                Line::from(holder_line(holder)),
                Line::from(format!("Tipo: {}", kind.label())),
            ];
            let fields = kind.fields();
            // The plan shows its default with the ID typed now.
            let jira_id = fields
                .iter()
                .position(|f| f.rule == Rule::JiraId)
                .map_or("", |i| values[i].as_str());
            if *plan_missing {
                // Wrapped here, so each row is a line and the cursor row stays right (NS-36).
                let warning = format!(
                    "Aviso: não existe {}. Informe outro caminho no campo do plano, ou siga \
                     sem ele.",
                    docs::plan_path(stages::trim_read(jira_id))
                );
                lines.push(Line::from(""));
                for row in wrap_words(&printable(&warning), inner_width.max(1)) {
                    lines.push(Line::styled(row, Style::new().fg(Color::Yellow)));
                }
            }
            let mut cursor = None;
            for (i, question) in fields.iter().enumerate() {
                lines.push(Line::from(""));
                let label = format!("{}:", stages::field_label(question, jira_id));
                lines.push(if i == *focus {
                    Line::styled(printable(&label), Style::new().add_modifier(Modifier::BOLD))
                } else {
                    Line::from(printable(&label))
                });
                match question.input {
                    Input::Line => {
                        let typed = field(&values[i]);
                        if i == *focus {
                            let row = u16::try_from(lines.len()).unwrap_or(u16::MAX);
                            cursor = Some((row, typed.chars().count()));
                        }
                        lines.push(Line::from(typed));
                    }
                    Input::Editor => lines.push(Line::styled(
                        editor_summary(&values[i]),
                        Style::new().add_modifier(Modifier::DIM),
                    )),
                }
            }
            (" Abrir agente ", lines, cursor)
        }
        // Drawn by `draw_prompt`, over the whole screen.
        Dialog::ConfirmPrompt { .. } | Dialog::Usage { .. } => return,
        Dialog::AgentError { message } => (
            " Agente não aberto ",
            message.lines().map(|l| Line::from(printable(l))).collect(),
            None,
        ),
        Dialog::ConfirmEndAgent { name, .. } => (
            " Encerrar agente ",
            vec![Line::from(format!(
                "Encerrar o agente {}? (s/N)",
                printable(name)
            ))],
            None,
        ),
        Dialog::ConfirmJailToggle {
            name,
            release: true,
            ..
        } => (
            " Liberar da jail ",
            vec![Line::from(format!(
                "Liberar o agente {} da jail? Ele reinicia e fica SEM a proteção da jail até \
                 fechar. (s/N)",
                printable(name)
            ))],
            None,
        ),
        Dialog::ConfirmJailToggle {
            name,
            release: false,
            ..
        } => (
            " Prender na jail ",
            vec![Line::from(format!(
                "Prender o agente {} na jail de novo? Ele reinicia e volta para a jail do \
                 projeto. (s/N)",
                printable(name)
            ))],
            None,
        ),
        Dialog::ConversationLost { agent, .. } => {
            let engine = agent.engine();
            let mut message = format!(
                "A conversa do agente {} não existe mais no {} (o histórico foi apagado ou \
                 o projeto mudou de pasta). Nada foi aberto.",
                printable(&agent.name),
                engine.key(),
            );
            if engine == crate::agents::Engine::Codex {
                message.push_str(" A conversa do codex continua em ~/.codex.");
            }
            (" Conversa não encontrada ", vec![Line::from(message)], None)
        }
        Dialog::AskChecks { suite, index, .. } => {
            let (commands, jail) = (&suite.checks, suite.jail.enabled);
            let mut lines = vec![Line::from(format!(
                "Rodar a suíte antes da IA? {}, {}:",
                count_of(commands.len(), "comando", "comandos"),
                if jail { "na jail" } else { "FORA DA JAIL" }
            ))];
            lines.extend(
                commands
                    .iter()
                    .map(|command| Line::from(format!("  {}", printable(&command.text)))),
            );
            let venv = suite.venv.map(crate::checks::Venv::folder);
            lines.extend(venv.map(|dir| Line::from(format!("Com a venv do projeto: {dir}"))));
            lines.push(Line::from(""));
            lines.push(choice_line("Rodar a suíte (recomendado)", *index == 0));
            lines.push(choice_line(
                "Abrir sem a suíte (o agente roda)",
                *index == 1,
            ));
            (" Suíte antes do Review ", lines, None)
        }
        Dialog::ConfirmResumeChecks { name, handover, .. } => {
            let ask = match handover {
                Handover::Result => "Retomar com o resultado da suíte?",
                Handover::Request => "Retomar pedindo que ele rode a suíte?",
            };
            (
                " Nova rodada do Review ",
                vec![Line::from(format!(
                    "O agente {} está parado. {ask} (s/N)",
                    printable(name)
                ))],
                None,
            )
        }
        Dialog::ConfirmStaleGiveBack { view, .. } => {
            (" Devolver ao Dev ", vec![giveback::stale_line(view)], None)
        }
        Dialog::GiveBack { view, index } => (
            " Devolver ao Dev ",
            giveback::dialog_lines(view, *index, inner_width, area.height.saturating_sub(2)),
            None,
        ),
        Dialog::ConfirmDropChecks {
            key,
            running,
            round,
            ..
        } => {
            let what = if *running {
                format!("Cancelar a suíte do {}?", printable(key))
            } else {
                format!("Descartar o resultado da suíte do {}?", printable(key))
            };
            let then = if *round {
                "O agente de Review continua como está."
            } else {
                "O Review não abre, e os logs desta suíte são apagados."
            };
            (
                if *running {
                    " Cancelar suíte "
                } else {
                    " Descartar suíte "
                },
                vec![Line::from(format!("{what} {then} (s/N)"))],
                None,
            )
        }
        Dialog::ConfirmArchive { agent } => (
            " Arquivar agente ",
            vec![Line::from(format!(
                "Arquivar o agente {}? Ele sai da árvore e volta com f. (s/N)",
                printable(&agent.name)
            ))],
            None,
        ),
        Dialog::ConfirmDeleteAgent { agent, live } => {
            let mut text = format!(
                "Apagar o agente {}? Ele sai do nick e não pode ser retomado por aqui. A \
                 conversa do claude continua em ~/.claude.",
                printable(&agent.name)
            );
            if *live {
                text.push_str(" Ele está rodando e será encerrado.");
            }
            (" Apagar agente ", vec![Line::from(text)], None)
        }
        Dialog::ConfirmDeleteAgentAgain { .. } => (
            " Apagar agente ",
            vec![Line::from("Tem certeza? Isso não tem volta. (s/N)")],
            None,
        ),
        Dialog::ConfirmQuit => (" Sair do nick ", vec![Line::from(quit_question(app))], None),
        Dialog::CaptureShortcut { first } => (
            " Trocar atalho ",
            vec![Line::from(match first {
                None => "Aperte a tecla do novo atalho. Esc cancela.".to_string(),
                Some(shortcut) => {
                    format!("Aperte {} de novo para confirmar.", shortcut.label())
                }
            })],
            None,
        ),
        Dialog::ChooseTicketStage { ticket, index } => {
            let mut lines = vec![
                Line::from(format!(
                    "Ticket {} — {}",
                    printable(&ticket.key),
                    printable(&ticket.title)
                )),
                Line::from(""),
                Line::from("Para qual etapa?"),
            ];
            for (i, stage) in TicketStage::ALL.iter().enumerate() {
                let current = if stage.key() == ticket.stage {
                    " (atual)"
                } else {
                    ""
                };
                let label = format!("{}{current}", stage.label());
                lines.push(choice_line(label, i == *index));
            }
            (" Mudar etapa ", lines, None)
        }
        Dialog::RejectReason { ticket, input } => {
            let (lines, cursor) = reason_lines(ticket, field(input));
            (" Rejeitar ticket ", lines, cursor)
        }
        Dialog::ConfirmStageChange {
            ticket,
            to: TicketStage::Rejected,
            reason,
            live,
        } => (
            " Rejeitar ticket ",
            rejection_lines(ticket, reason.as_deref(), live),
            None,
        ),
        Dialog::ConfirmStageChange { ticket, to, .. } => (
            " Mudar etapa ",
            vec![Line::from(format!(
                "Mudar a etapa do ticket {} de {} para {}? (s/N)",
                printable(&ticket.key),
                printable(&tickets::stage_label(&ticket.stage)),
                to.label()
            ))],
            None,
        ),
        Dialog::EditId { ticket, input } => {
            let (lines, cursor) = id_lines(&ticket.key, "ticket", field(input));
            (" Editar ID ", lines, cursor)
        }
        Dialog::ConfirmEditId { ticket, new, moves } => (
            " Editar ID ",
            confirm_id_lines(&ticket.key, "o ticket", new, *moves),
            None,
        ),
        Dialog::ConfirmRemove {
            project,
            tickets,
            agents,
            live,
            epics,
        } => (
            " Remover projeto ",
            vec![Line::from(removal_question(
                &printable(&project.name),
                &printable(&project.path.to_string_lossy()),
                *tickets,
                *agents,
                *live,
                *epics,
            ))],
            None,
        ),
    };
    let popup = dialog_area(area, &lines);
    if popup.width < 3 || popup.height < 3 {
        return;
    }
    frame.render_widget(Clear, popup);
    let block = dialog_block(dialog).title(title);
    let inner = block.inner(popup);
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        popup,
    );
    if let Some((row, column)) = cursor {
        // The cursor after the typed text of the field, as long as it fits in the box.
        let column = u16::try_from(column).unwrap_or(u16::MAX);
        if column < inner.width && inner.height > row {
            frame.set_cursor_position(Position::new(inner.x + column, inner.y + row));
        }
    }
}

/// The rows of the tree the old bin/nick-init printed after it created the config (NS-82, D5: the
/// create form shows them above its buttons), with the texts of the bash.
pub const CONFIG_TREE_LINES: [&str; 5] = [
    "  .gitignore   versionado: ignora tudo em .nick/ menos ele e o nick.conf",
    "  nick.conf    versionado: configuração do projeto",
    "  troca/       não versionada: troca de arquivos com os agentes",
    "  docs/        não versionada: plano, review e prints de cada ticket (docs/<ID>/)",
    "Versione .nick/nick.conf e .nick/.gitignore junto com o projeto.",
];

/// The rows the comment of the key in focus keeps below the buttons of the config form, its blank
/// row included, before the fields take the rest (they scroll).
const COMMENT_ROWS: usize = 5;

/// The rows of the config form (NS-82) in a box `width` wide with `budget` rows inside: the file
/// on top (and, in the update, the keys missing, in yellow since the NS-103); the fields, two rows
/// each (`<label> (<KEY>)`, bold when in focus and yellow when missing, and its value: the text,
/// the note of the key, dim, when the text is empty, or the choice `true`/`false` of a toggle),
/// scrolled so the field in focus is always shown; the tree of the
/// create form; the note; the buttons; and the comment of the key in focus (`comment_rows`), cut
/// with a "…" when it does not fit (never a field nor a button). The cursor at the end of the text field in focus.
fn config_form_lines(
    form: &ConfigForm,
    width: u16,
    budget: usize,
) -> (Vec<Line<'static>>, Option<(u16, usize)>) {
    let red = Style::new().fg(Color::Red);
    // NS-103: a key the file lacks is a notice, not an error: what the form shows in it is the
    // value it already has (its default).
    let yellow = Style::new().fg(Color::Yellow);
    let wrapped = |text: &str| wrap_words(&printable(text), width.max(1));
    let file = projects::config_file(&form.dir);
    let mut top: Vec<Line<'static>> = wrapped(&file.to_string_lossy())
        .into_iter()
        .map(Line::from)
        .collect();
    if form.mode == ConfigMode::Update {
        let warning = format!(
            "Chaves novas: {}. O que aparece nelas é o padrão (vazio usa o padrão da chave); é só \
             salvar para acrescentá-las no fim do arquivo.",
            form.missing.join(", ")
        );
        top.extend(
            wrapped(&warning)
                .into_iter()
                .map(|row| Line::styled(row, yellow)),
        );
    }
    top.push(Line::from(""));
    // The fields, two rows each.
    let mut fields: Vec<Line<'static>> = Vec::new();
    let mut cursor_row = None;
    for (i, key) in config::NICK_KEYS.iter().enumerate() {
        let mut style = Style::new();
        if form.missing.contains(&key.name) {
            style = style.fg(Color::Yellow);
        }
        if i == form.focus {
            style = style.add_modifier(Modifier::BOLD);
        }
        let label = format!("{} ({}):", key.label, key.name);
        fields.push(Line::styled(input_tail(&label, width), style));
        let value = &form.values[i];
        if config::is_toggle(key.name) {
            let choice = |text: &'static str| {
                let mark = if value == text { "(•) " } else { "( ) " };
                Span::raw(format!("{mark}{text}"))
            };
            fields.push(Line::from(vec![
                Span::raw("  "),
                choice("true"),
                Span::raw("   "),
                choice("false"),
            ]));
        } else {
            let typed = input_tail(&printable(value), width);
            if i == form.focus {
                cursor_row = Some((fields.len(), typed.chars().count()));
            }
            if value.is_empty() && !key.note.is_empty() {
                // NS-103: what leaving it empty does, in the one row of the value.
                let hint = if Span::raw(key.note).width() > usize::from(width) {
                    ending_in_ellipsis(key.note, width)
                } else {
                    key.note.to_string()
                };
                fields.push(Line::styled(hint, Style::new().add_modifier(Modifier::DIM)));
            } else {
                fields.push(Line::from(typed));
            }
        }
    }
    let mut bottom: Vec<Line<'static>> = vec![Line::from("")];
    if form.mode == ConfigMode::Create {
        bottom.push(Line::from("Estrutura do nick em .nick/:"));
        bottom.extend(CONFIG_TREE_LINES.iter().map(|row| Line::from(*row)));
        bottom.push(Line::from(""));
    }
    if let Some(note) = &form.note {
        bottom.extend(wrapped(note).into_iter().map(|row| Line::styled(row, red)));
        bottom.push(Line::from(""));
    }
    let len = config::NICK_KEYS.len();
    let button = |label: &'static str, at: usize| {
        let style = if form.focus == at {
            Style::new().add_modifier(Modifier::REVERSED)
        } else {
            Style::new()
        };
        Span::styled(label, style)
    };
    bottom.push(Line::from(vec![
        button("[ Salvar ]", len),
        Span::raw("   "),
        button("[ Cancelar ]", len + 1),
    ]));
    let mut comment: Vec<Line<'static>> = Vec::new();
    if let Some(key) = form.focused_key() {
        comment.push(Line::from(""));
        comment.extend(
            comment_rows(key.comment, width)
                .into_iter()
                .map(|row| Line::styled(row, Style::new().add_modifier(Modifier::DIM))),
        );
    }
    // The window of the fields: what is left after a few rows of the comment (`COMMENT_ROWS`, or
    // less when it is shorter), in whole fields (two rows each, never a label without its value),
    // at least one; the comment then takes what is left after the fields.
    let fixed = top.len() + bottom.len();
    let reserved = comment.len().min(COMMENT_ROWS);
    let window = budget
        .saturating_sub(fixed + reserved)
        .clamp(2, fields.len())
        / 2
        * 2;
    // A comment cut ends in "…" (its first row is the blank one: a cut to it shows no text).
    let room = budget.saturating_sub(fixed + window);
    if room < comment.len() {
        comment.truncate(room);
        if room > 1
            && let Some(last) = comment.last_mut()
        {
            let text: String = last
                .spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect();
            *last = Line::styled(
                ending_in_ellipsis(&text, width),
                Style::new().add_modifier(Modifier::DIM),
            );
        }
    }
    let focus_end = if form.focus < len {
        2 * form.focus + 2
    } else {
        fields.len()
    };
    let scroll = focus_end.saturating_sub(window);
    let mut lines = top;
    let first = lines.len();
    lines.extend(fields.into_iter().skip(scroll).take(window));
    lines.extend(bottom);
    lines.extend(comment);
    let cursor = cursor_row.and_then(|(row, column)| {
        let row = row.checked_sub(scroll).filter(|row| *row < window)?;
        Some((u16::try_from(first + row).ok()?, column))
    });
    (lines, cursor)
}

/// The rows of the comment of a key of the registry in the config form, `width` wide. The lines
/// of its source not indented are paragraphs, joined and broken again at the width of the form
/// (validation of the NS-82: broken at the lines of the source, a long line left a word alone on
/// a row); an indented line (an example, an item of a list) starts a row of its own and keeps
/// its indentation; a blank line stays.
fn comment_rows(comment: &str, width: u16) -> Vec<String> {
    let width = width.max(1);
    let mut rows = Vec::new();
    let mut paragraph = String::new();
    let flush = |paragraph: &mut String, rows: &mut Vec<String>| {
        if !paragraph.is_empty() {
            rows.extend(wrap_words(&std::mem::take(paragraph), width));
        }
    };
    for line in comment.split('\n') {
        let line = printable(line);
        if line.trim().is_empty() {
            flush(&mut paragraph, &mut rows);
            rows.push(String::new());
        } else if line.starts_with(' ') {
            flush(&mut paragraph, &mut rows);
            rows.extend(
                wrap_keeping_spaces(&line, width)
                    .into_iter()
                    .map(|row| row.trim_end().to_string()),
            );
        } else {
            if !paragraph.is_empty() {
                paragraph.push(' ');
            }
            paragraph.push_str(&line);
        }
    }
    flush(&mut paragraph, &mut rows);
    rows
}

/// `row` ending in "…" within `width` columns: the sign that the text goes on past the rows
/// shown.
fn ending_in_ellipsis(row: &str, width: u16) -> String {
    let mut text = row.trim_end().to_string();
    while !text.is_empty() && Span::raw(text.as_str()).width() + 1 > usize::from(width) {
        text.pop();
    }
    let mut text = text.trim_end().to_string();
    text.push('…');
    text
}

/// An editor field in the form: `(vazio — Enter abre o editor)`, or its first line and how
/// many lines it has.
fn editor_summary(text: &str) -> String {
    if text.is_empty() {
        return "(vazio — Enter abre o editor)".to_string();
    }
    let count = text.lines().count().max(1);
    let first = printable(text.lines().next().unwrap_or(""));
    let lines = if count == 1 {
        "1 linha".to_string()
    } else {
        format!("{count} linhas")
    };
    format!("{first} ({lines}; Enter edita)")
}

/// The keys of the preview of the prompt.
const PROMPT_KEYS: &str = "↑/↓/PgUp/PgDn/Home/End rolar · s enviar · n/Esc cancelar";

/// `line` broken into rows of at most `width` columns, at the last space that fits when there is
/// one (the spaces are kept, unlike `wrap_words`: the indentation of the prompt shows). Linear:
/// each row looks at most at the characters that fit in it, measured on slices of `line` (review
/// of the NS-35: a long description reaches 128 KiB).
fn wrap_keeping_spaces(line: &str, width: u16) -> Vec<String> {
    let width = usize::from(width.max(1));
    if line.is_empty() {
        return vec![String::new()];
    }
    let mut rows = Vec::new();
    let mut start = 0;
    while start < line.len() {
        let rest = &line[start..];
        let mut used = 0;
        let mut end = start;
        // Where the row ends when it breaks at the last space (after it), a space that is not
        // the first character of the row.
        let mut after_space = None;
        for (at, c) in rest.char_indices() {
            let size = Span::raw(&rest[at..at + c.len_utf8()]).width();
            // A character wider than the row still goes, alone.
            if used + size > width && end > start {
                break;
            }
            used += size;
            end = start + at + c.len_utf8();
            if c == ' ' && at > 0 {
                after_space = Some(end);
            }
        }
        if end < line.len()
            && let Some(cut) = after_space
        {
            end = cut;
        }
        rows.push(line[start..end].to_string());
        start = end;
    }
    rows
}

/// `line` with each tab turned into the spaces up to the next column multiple of 8, as a
/// terminal shows it: in the preview only (`printable` would show a `?`), the prompt itself keeps
/// the tab.
fn expand_tabs(line: &str) -> String {
    if !line.contains('\t') {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len() + 8);
    let mut column = 0;
    for c in line.chars() {
        if c == '\t' {
            let spaces = 8 - column % 8;
            out.extend(std::iter::repeat_n(' ', spaces));
            column += spaces;
        } else {
            out.push(c);
            column += Span::raw(c.encode_utf8(&mut [0; 4]) as &str).width();
        }
    }
    out
}

/// Where the preview of the prompt goes on a screen of `area`: everything above the help line
/// (the keys of the preview are there, as in the other dialogs), the status row included.
fn prompt_area(area: Rect, areas: Areas) -> Rect {
    Rect {
        height: areas.help.y.saturating_sub(area.y),
        ..area
    }
}

/// Where the parts of the preview of the prompt go in `area` (`prompt_area`).
struct PromptLayout {
    /// The bordered box, with a margin of one cell.
    outer: Rect,
    /// On top: the jail status (and `FORA DA JAIL` out of it) and the warnings.
    top: Vec<Line<'static>>,
    top_area: Rect,
    /// The prompt, word wrapped: every row, of which the window shows `body.height`.
    prompt: Vec<String>,
    body: Rect,
    bottom_area: Rect,
}

/// The rows of the top of the preview: out of the jail, the warning in red and bold (as in the
/// header of an agent); the status lines of `jail_print_status`; and the warnings of the render.
fn prompt_top(precheck: &Precheck, rendered: &Rendered, width: u16) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    if !precheck.jail {
        let red = Style::new().fg(Color::Red).add_modifier(Modifier::BOLD);
        for row in wrap_words(&format!("{OFF_JAIL}."), width) {
            lines.push(Line::styled(row, red));
        }
    }
    let texts = rendered.status.lines().chain(
        rendered
            .warning
            .as_deref()
            .map_or("", |warning| warning)
            .lines(),
    );
    for text in texts {
        for row in wrap_words(&printable(text), width) {
            lines.push(Line::from(row));
        }
    }
    lines
}

/// The bottom of the preview: where the window is, the question of the old menu and where the
/// log is (the keys are on the help line).
fn prompt_bottom(
    rendered: &Rendered,
    engine: Engine,
    scroll: usize,
    shown: usize,
    total: usize,
) -> Vec<String> {
    let last = (scroll + shown).min(total);
    vec![
        format!(
            "linhas {}–{last} de {total}",
            (scroll + 1).min(total.max(1))
        ),
        // NS-70: the program of the engine (`claude`, `codex`).
        format!("Confirma o envio para o {}? (s/N)", engine.key()),
        format!("Salvo em {}", printable(&rendered.log.to_string_lossy())),
    ]
}

fn prompt_layout(
    area: Rect,
    precheck: &Precheck,
    rendered: &Rendered,
    engine: Engine,
) -> PromptLayout {
    let outer = Rect {
        x: area.x + 1.min(area.width / 2),
        y: area.y + 1.min(area.height / 2),
        width: area.width.saturating_sub(2),
        height: area.height.saturating_sub(2),
    };
    let inner = Block::bordered().inner(outer);
    let width = inner.width.max(1);
    let third = (inner.height / 3).max(1);
    let top = prompt_top(precheck, rendered, width);
    let top_rows = u16::try_from(top.len()).unwrap_or(u16::MAX).min(third);
    // The bottom: its 3 lines, wrapped at most to a third.
    let bottom_rows: u16 = prompt_bottom(rendered, engine, 0, 0, 0)
        .iter()
        .map(|line| u16::try_from(wrap_words(line, width).len()).unwrap_or(u16::MAX))
        .sum::<u16>()
        .min(third);
    // A blank row under the top separates it from the prompt.
    let gap = u16::from(top_rows > 0);
    let body_rows = inner.height.saturating_sub(top_rows + gap + bottom_rows);
    let prompt = rendered
        .prompt
        .lines()
        .flat_map(|line| wrap_keeping_spaces(&printable(&expand_tabs(line)), width))
        .collect();
    PromptLayout {
        outer,
        top,
        top_area: Rect {
            height: top_rows,
            ..inner
        },
        prompt,
        body: Rect {
            y: inner.y + top_rows + gap,
            height: body_rows,
            ..inner
        },
        bottom_area: Rect {
            y: inner.y + top_rows + gap + body_rows,
            height: bottom_rows,
            ..inner
        },
    }
}

/// What the preview of the prompt shows of its dialog (NS-70: the engine joined the check and the
/// rendered prompt).
struct Preview<'a> {
    precheck: &'a Precheck,
    rendered: &'a Rendered,
    engine: Engine,
}

/// The window of the preview of the prompt open in `app`, on a screen of `area`: the rows of the
/// prompt shown at a time (a page) and the largest scroll (its end), for the loop to give the App
/// (`App::set_prompt_window`) before each key; so for the consumption and, without a dialog, for
/// the results of a suite on the panel (NS-96). None without any of them.
pub fn prompt_window(app: &App, area: Rect) -> Option<(usize, usize)> {
    if matches!(app.dialog, Some(Dialog::Usage { .. })) {
        let outer = prompt_area(area, layout(app, area)).inner(ratatui::layout::Margin::new(1, 1));
        let rows = outer.height.saturating_sub(2) as usize;
        return Some((
            rows,
            usage_lines(app, outer.width.saturating_sub(2))
                .len()
                .saturating_sub(rows),
        ));
    }
    if app.dialog.is_none() {
        let node = app.checks_panel()?;
        let inner = Block::bordered().inner(layout(app, area).panel);
        return suite::check_window(app, node, inner.width, inner.height);
    }
    let (precheck, rendered, engine) = app.prompt_preview()?;
    let layout = prompt_layout(
        prompt_area(area, layout(app, area)),
        precheck,
        rendered,
        engine,
    );
    let rows = usize::from(layout.body.height);
    Some((rows, layout.prompt.len().saturating_sub(rows)))
}

fn motor_label(key: &str) -> &'static str {
    crate::agents::Engine::from_key(key).map_or("?", |e| e.label())
}
fn severity_text(values: Option<[i64; 3]>) -> String {
    values.map_or_else(
        || "sem dados".into(),
        |[h, m, l]| format!("alta {h}, média {m}, baixa {l}"),
    )
}

fn quality_panel(report: &crate::usage::Report, width: u16) -> Vec<String> {
    let mut lines = Vec::new();
    let mut rounds = 0;
    let mut known = false;
    let mut missing = false;
    let compact = width < 38;
    let mut sum = [0i64; 3];
    let mut interventions = None;
    let mut partial = false;
    for m in report.motors.values() {
        rounds += m.quality.rounds.len();
        if let Some((v, incomplete)) = m.quality.severity() {
            known = true;
            missing |= incomplete;
            for (s, n) in sum.iter_mut().zip(v) {
                *s = s.saturating_add(n);
            }
        } else {
            missing |= !m.quality.rounds.is_empty();
        }
        for a in m.quality.stages.values() {
            if let Some(n) = a.interventions {
                *interventions.get_or_insert(0usize) += n;
            }
            partial |= a.partial || a.interventions.is_none();
        }
    }
    let count = metric((rounds > 0).then_some(rounds as i64));
    let totals = known.then_some(sum);
    let incomplete = if known && missing { " (parcial)" } else { "" };
    let n = metric(interventions.map(|v| v as i64));
    let mark = if partial && interventions.is_some() {
        " (parcial)"
    } else {
        ""
    };
    let reopened = report.reopened;
    if rounds == 0
        && interventions.is_none()
        && report
            .motors
            .values()
            .all(|m| m.quality.alerts.iter().all(|a| !a.active))
    {
        return if !compact {
            vec![format!("Qualidade: sem dados · reaberto {reopened}×")]
        } else {
            vec!["Review: sem dados".into(), format!("Reaberto {reopened}×")]
        };
    }
    let full = format!(
        "Review: {count} · {}{incomplete} · intervenções {n}{mark} · reaberto {reopened}×",
        severity_text(totals)
    );
    if full.chars().count() <= width as usize {
        lines.push(full);
    } else {
        lines.push(format!("Review: {count}"));
        lines.push(totals.map_or_else(
            || "Grav.: sem dados".into(),
            |[h, m, l]| format!("A{h} M{m} B{l}{incomplete}"),
        ));
        lines.push(format!("Interv. {n}{mark}"));
        lines.push(format!("Reaberto {reopened}×"));
    }
    for (engine, m) in &report.motors {
        for alert in m.quality.alerts.iter().filter(|a| a.active) {
            use crate::quality::AlertKind;
            let motor = motor_label(engine);
            let label = match &alert.kind {
                AlertKind::Tokens(stage) => stage.as_str(),
                AlertKind::Rework => "rodadas",
            };
            let factor = alert.factor;
            let full = format!("Alerta: {motor} · {}", alert.reason);
            lines.push(if compact {
                let tag = match &alert.kind {
                    AlertKind::Tokens(stage) => stage.chars().take(3).collect::<String>(),
                    AlertKind::Rework => "rod".into(),
                };
                format!(
                    "Alerta: {tag} {} >{factor}×",
                    if engine == "claude" { "Cl" } else { "Cx" }
                )
            } else if full.chars().count() <= width as usize {
                full
            } else {
                format!("Alerta: {label} {motor} >{factor}× med.")
            });
        }
    }
    lines
}

fn escape_rate(counts: crate::quality::Origins) -> String {
    let escaped = counts.escaped;
    let marked = escaped.saturating_add(counts.introduced);
    let rate = if marked == 0 {
        "sem dados".into()
    } else {
        format!(
            "{:.0}% ({escaped} de {marked})",
            100. * escaped as f64 / marked as f64
        )
    };
    let mut line = format!("Taxa de escape: {rate}");
    if counts.unmarked > 0 {
        line.push_str(&format!(" · sem marca {}", counts.unmarked));
    }
    line
}
fn quality_lines(app: &App, lines: &mut Vec<String>) {
    let report = &app.usage;
    if matches!(app.selected(), NodeId::Project(_)) {
        lines.push("Linha de base".into());
        if report.baseline.is_empty() {
            lines.push("sem dados".into());
            return;
        }
        let median = |v: &[i64]| {
            crate::quality::median(v).map_or_else(|| "sem dados".into(), |n| n.to_string())
        };
        for ((engine, stage), b) in &report.baseline {
            lines.push(format!(
                "{} · {} · {} a {}",
                motor_label(engine),
                if stage.is_empty() {
                    "sem etapa".into()
                } else {
                    crate::tickets::stage_label(stage)
                },
                short_date(&b.first),
                short_date(&b.last)
            ));
            lines.push(format!(
                "{} sessões · {} tickets concluídos · mediana {} tokens",
                b.sessions,
                b.done,
                median(&b.tokens)
            ));
            if stage == "review" {
                lines.push(format!("Mediana de rodadas: {}", median(&b.rounds)));
            }
        }
        lines.push("Só tickets concluídos com dados completos entram nas medianas. Sessões sem chamadas ficam fora. Rodadas antigas são estimadas e podem incluir perguntas. Registros apagados não são recuperados. Excluir o ticket apaga as reaberturas.".into());
        return;
    }
    lines.push("Qualidade".into());
    let rounds =
        crate::quality::ordered_rounds(report.motors.values().flat_map(|m| &m.quality.rounds));
    if !matches!(app.selected(), NodeId::Agent(_)) {
        lines.push(format!("Reaberturas: {}", report.reopened));
    }
    if report.motors.is_empty() {
        lines.push("sem dados".into());
    }
    for (engine, m) in &report.motors {
        let q = &m.quality;
        let label = motor_label(engine);
        if !matches!(app.selected(), NodeId::Agent(_)) {
            let n = metric((!q.rounds.is_empty()).then_some(q.rounds.len() as i64));
            lines.push(format!("{label} · rodadas: {n}"));
        }
        if matches!(app.selected(), NodeId::Epic(_)) {
            continue;
        }
        if matches!(app.selected(), NodeId::Ticket(_)) {
            for (i, r) in q.rounds.iter().enumerate() {
                let status = match r.approved {
                    Some(true) => "aprovado",
                    Some(false) => "reprovado",
                    None if r.estimated => "sem dados (estimado)",
                    None => "sem dados",
                };
                let marks = match r.origins {
                    Some([a, b])
                        if rounds.first().is_some_and(|first| !std::ptr::eq(*first, r)) =>
                    {
                        format!(" · escapou {a}, correção {b}")
                    }
                    _ => String::new(),
                };
                lines.push(format!(
                    "{} · {} · {status} · {}{marks}",
                    i + 1,
                    short_date(&r.at),
                    severity_text(r.severity)
                ));
            }
            if let Some(n) = q.approved_at() {
                lines.push(format!("Aprovação na rodada {n}"));
            }
            if let Some((v, partial)) = q.severity() {
                lines.push(format!(
                    "Total: {}{}",
                    severity_text(Some(v)),
                    if partial { " (parcial)" } else { "" }
                ));
            }
        }
        for (stage, a) in &q.stages {
            lines.push(format!(
                "{label} · {} · intervenções: {}{}",
                crate::tickets::stage_label(stage),
                metric(a.interventions.map(|n| n as i64)),
                if a.partial { " (parcial)" } else { "" }
            ));
        }
    }
    if matches!(app.selected(), NodeId::Ticket(_)) {
        lines.push(escape_rate(crate::quality::later_problems(&rounds).1));
        lines.push("Alertas".into());
        if report.motors.values().all(|m| m.quality.alerts.is_empty()) {
            lines.push("sem dados".into());
        }
        for (engine, m) in &report.motors {
            for alert in &m.quality.alerts {
                let reason = &alert.reason;
                lines.push(format!(
                    "{} {} · {reason}",
                    if alert.active {
                        "Alerta:"
                    } else {
                        "Sem alerta:"
                    },
                    motor_label(engine)
                ));
            }
        }
    }
}

/// NS-91: the `Variante:` lines of a ticket or an agent and, on the project, the section
/// `Variantes` of each stage and engine with a draw: each group against the default, the ratios
/// with their interval, the small sample, the refusals and the verdict.
fn variant_lines(report: &crate::variants::VariantReport, lines: &mut Vec<String>, width: u16) {
    let label =
        |stage: &str| crate::agents::Stage::from_key(stage).map_or("?", crate::stages::role_label);
    for ((stage, engine), name) in &report.labels {
        lines.push(format!(
            "Variante: {} · {} · {}",
            printable(name),
            label(stage),
            motor_label(engine)
        ));
    }
    for ((stage, engine), section) in &report.sections {
        lines.push(format!(
            "Variantes · {} · {}",
            label(stage),
            motor_label(engine)
        ));
        section_lines(section, SectionText::Variants, lines, width);
    }
    // NS-96: the suite before the Review, by what each Review received. NS-108: the corrections,
    // by whether the rejected rounds went back.
    for (title, text, sections) in [
        ("Suíte antes do Review", SectionText::Suite, &report.suite),
        (
            "Origem dos problemas do Review",
            SectionText::Origins,
            &report.origins,
        ),
        (
            "Correções devolvidas ao Dev",
            SectionText::GiveBack,
            &report.givebacks,
        ),
    ] {
        for (engine, of) in sections {
            lines.push(format!("{title} · {}", motor_label(engine)));
            section_lines(&of.section, text, lines, width);
            if of.mixed > 0 {
                lines.push(format!("mistos: {} (fora da comparação)", of.mixed));
            }
        }
    }
}

/// What a comparison is of, for its words.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SectionText {
    Origins,
    Variants,
    /// NS-96: nothing is drawn nor refused.
    Suite,
    /// NS-108: the same, with the consumption of the corrections in the place of the stage.
    GiveBack,
}

/// The baseline of `section` and each group against it: the ratios with their interval, the small
/// sample, the refusals (of the variants) and the verdict.
fn section_lines(
    section: &crate::variants::Section,
    text: SectionText,
    lines: &mut Vec<String>,
    width: u16,
) {
    use crate::variants::{Interval, Summary, VARIANT_MIN_TICKETS, Verdict, biased};
    let (baseline, in_base) = match text {
        SectionText::Variants => ("padrão", "no padrão"),
        SectionText::Origins => ("sem marcas", "sem marcas"),
        SectionText::Suite => ("sem resumo", "sem resumo"),
        SectionText::GiveBack => ("sem entrega", "sem entrega"),
    };
    let measured = match text {
        SectionText::Variants | SectionText::Origins | SectionText::Suite => "etapa",
        SectionText::GiveBack => "correções",
    };
    let number = |n: Option<f64>| {
        n.map_or_else(
            || "sem dados".into(),
            |v| {
                format!("{v:.2}")
                    .trim_end_matches('0')
                    .trim_end_matches('.')
                    .replace('.', ",")
            },
        )
    };
    let summary = |lines: &mut Vec<String>, name: &str, s: &Summary| {
        lines.push(format!("{} · {} tickets", printable(name), s.n));
        lines.push(format!(
            "ticket {} · {measured} {}",
            number(s.ticket),
            number(s.stage)
        ));
        lines.push(format!(
            "rodadas {} · alta {} · média {} · baixa {}",
            number(s.rounds),
            number(s.severity.map(|v| v[0])),
            number(s.severity.map(|v| v[1])),
            number(s.severity.map(|v| v[2]))
        ));
        lines.push(format!(
            "intervenções {} · reaberturas {}",
            number(s.interventions),
            number(s.reopened)
        ));
        if text == SectionText::Origins {
            lines.push(format!(
                "Problemas depois da 1ª rodada · mediana {}",
                number(s.later)
            ));
            if name != baseline {
                lines.push(escape_rate(s.origins));
            }
        }
    };
    let ratio = |i: Option<Interval>| {
        i.map_or_else(
            || "sem dados".into(),
            |i| format!("{:.2}× (90%: {:.2}–{:.2})", i.point, i.low, i.high).replace('.', ","),
        )
    };
    summary(lines, baseline, &section.baseline);
    for group in &section.groups {
        summary(lines, &group.name, &group.summary);
        lines.push(format!("ticket {}", ratio(group.ticket)));
        lines.push(format!("{measured} {}", ratio(group.stage)));
        if section.baseline.n.min(group.summary.n) < VARIANT_MIN_TICKETS {
            let in_group = match text {
                SectionText::Variants => "na variante",
                SectionText::Origins | SectionText::Suite | SectionText::GiveBack => &group.name,
            };
            lines.push(format!(
                "amostra pequena: {} de {VARIANT_MIN_TICKETS} {in_base}, \
                 {} de {VARIANT_MIN_TICKETS} {in_group}",
                section.baseline.n, group.summary.n
            ));
        }
        if text == SectionText::Variants {
            lines.push(format!(
                "recusas: {} de {} sorteios",
                group.refused, group.draws
            ));
            if biased(group.refused, group.draws) {
                lines.push("muitas recusas: o resultado pode estar enviesado".into());
            }
        }
        let (v, reason) = group.decision;
        let action = match v {
            Verdict::Adopt => "adotar",
            Verdict::Reject => "rejeitar",
            Verdict::More => "testar mais",
        };
        let prefix = if width < 50 {
            "Veredito"
        } else {
            "Veredito sugerido"
        };
        lines.push(format!("{prefix}: {action}. {reason}"));
    }
}

fn usage_lines(app: &App, width: u16) -> Vec<String> {
    let report = &app.usage;
    let mut lines = vec![
        "Claude e Codex contam tokens de formas diferentes: não compare os números entre eles."
            .to_owned(),
        "↑ entrada nova · cache reaproveitado · ↓ saída".into(),
    ];
    if report.motors.is_empty() {
        lines.push("sem dados".into());
    }
    let detail = |name: &str, t: &crate::usage::Totals| {
        if t.calls == 0 {
            return format!("{} · {}", printable(name), compact_usage(t));
        }
        format!(
            "{} · {} · {}",
            printable(name),
            compact_usage(t),
            crate::paths::count_of(t.calls, "chamada", "chamadas")
        )
    };
    for (key, m) in &report.motors {
        lines.push(String::new());
        lines.push(
            format!("{} · Total {}", motor_label(key), report.label)
                .trim_end()
                .to_owned(),
        );
        lines.push(compact_usage(&m.total));
        if m.missing > 0 {
            lines.push(format!(
                "sem dados de {}",
                crate::paths::count_of(m.missing, "agente", "agentes")
            ));
        }
        if m.total.calls == 0 && m.after.calls == 0 {
            if matches!(app.selected(), NodeId::Agent(_)) {
                for (session, t) in &m.sessions {
                    lines.push(detail(session, t));
                }
            }
            continue;
        }
        if matches!(app.selected(), NodeId::Ticket(_)) {
            lines.push("dos quais".into());
            for (name, t) in [("Correções", &m.corrections), ("Novos Reviews", &m.reviews)] {
                if t.calls == 0 {
                    lines.push(format!("{name} · nenhuma chamada"))
                } else {
                    lines.push(detail(name, t))
                }
            }
            if m.after.calls > 0 {
                lines.push(detail(
                    if report.label == "até a rejeição" {
                        "após a rejeição"
                    } else {
                        "após a aprovação"
                    },
                    &m.after,
                ))
            }
        }
        if matches!(app.selected(), NodeId::Project(_)) {
            lines.push(format!(
                "{} · {} a {}",
                crate::paths::count_of(m.sessions.len(), "sessão", "sessões"),
                short_date(&m.first),
                short_date(&m.last)
            ));
        }
        if matches!(app.selected(), NodeId::Project(_) | NodeId::Epic(_)) {
            for (ticket, t) in &m.tickets {
                lines.push(detail(ticket, t))
            }
        }
        if !matches!(app.selected(), NodeId::Agent(_)) {
            for (stage, t) in &m.stages {
                if stage.is_empty() {
                    continue;
                }
                lines.push(detail(&crate::tickets::stage_label(stage), t))
            }
        }
        if matches!(app.selected(), NodeId::Ticket(_) | NodeId::Epic(_)) {
            for (agent, t) in &m.agents {
                lines.push(detail(agent, t))
            }
        }
        if matches!(app.selected(), NodeId::Agent(_)) {
            for (session, t) in &m.sessions {
                lines.push(detail(session, t));
                lines.push(format!("Maior contexto · {}", metric(t.peak)));
                lines.push(format!(
                    "Modelos · {}",
                    if t.models.is_empty() {
                        "sem dados".into()
                    } else {
                        printable(&t.models.iter().cloned().collect::<Vec<_>>().join(", "))
                    }
                ));
            }
        }
    }
    lines.push(String::new());
    quality_lines(app, &mut lines);
    variant_lines(&app.usage.variants, &mut lines, width);
    lines.push("Cota".into());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    for engine in crate::agents::Engine::ALL {
        let mut found = false;
        for (_, q) in report.quotas.iter().filter(|(key, _)| key == engine.key()) {
            found = true;
            let window = match q.window_minutes {
                300 => "5 h".into(),
                10080 => "7 dias".into(),
                n => format!("{n} min"),
            };
            let value = if q.resets_at <= now {
                "sem dados recentes".into()
            } else {
                format!("{}% · {}", q.used_percent, short_date(&q.sampled_at))
            };
            lines.push(format!("{} · {window} · {value}", engine.label()))
        }
        if !found {
            lines.push(format!("{} · sem dados", engine.label()))
        }
    }
    lines
        .into_iter()
        .flat_map(|line| wrap_words(&line, width))
        .collect()
}

/// The preview of the prompt (NS-35), over the screen above the help line (cleared whole, so
/// nothing of the list behind shows), in a box with a margin of one cell: the jail status and the
/// warnings on top, the prompt in the middle (word wrapped, from the row `scroll`), and the
/// position, the `(s/N)` question and the log at the bottom.
fn draw_prompt(frame: &mut Frame, area: Rect, dialog: &Dialog, preview: Preview, scroll: usize) {
    let Preview {
        precheck,
        rendered,
        engine,
    } = preview;
    frame.render_widget(Clear, area);
    let layout = prompt_layout(area, precheck, rendered, engine);
    if layout.outer.width < 3 || layout.outer.height < 3 {
        return;
    }
    frame.render_widget(dialog_block(dialog).title(" Prompt final "), layout.outer);
    frame.render_widget(Paragraph::new(layout.top.clone()), layout.top_area);
    let rows = usize::from(layout.body.height);
    let scroll = scroll.min(layout.prompt.len().saturating_sub(rows));
    let shown: Vec<Line> = layout
        .prompt
        .iter()
        .skip(scroll)
        .take(rows)
        .map(|row| Line::from(row.as_str()))
        .collect();
    let count = shown.len();
    frame.render_widget(Paragraph::new(shown), layout.body);
    let bottom: Vec<Line> = prompt_bottom(rendered, engine, scroll, count, layout.prompt.len())
        .iter()
        .flat_map(|line| wrap_words(line, layout.bottom_area.width))
        .map(Line::from)
        .collect();
    frame.render_widget(Paragraph::new(bottom), layout.bottom_area);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Button, Dialog, Focus, NewItem, Row, Screen, TicketField};
    use crate::db::Db;
    use crate::projects::{Availability, Project};
    use crate::stages::StageType;
    use crate::tickets::Ticket;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;
    use ratatui::style::{Color, Modifier};
    use std::path::PathBuf;

    struct Fixture {
        _tmp: tempfile::TempDir,
        app: App,
    }

    #[test]
    fn usage_help_fits_previous_height() {
        let f = fixture();
        for width in [40, 80] {
            let count = Some("9, 9 com saída nova".to_string());
            let rows = |before: bool| {
                HELP_STATES
                    .iter()
                    .map(|&state| {
                        let mut line = help_text_for(
                            &f.app,
                            state,
                            false,
                            None,
                            count.clone(),
                            Marks::default(),
                        );
                        if before {
                            line = line.replace("u uso · ", "");
                        }
                        wrap_words(&line, width).len()
                    })
                    .max()
                    .unwrap()
            };
            assert_eq!(rows(false), rows(true), "{width} columns");
        }
    }

    /// NS-108: the `b` of the ticket and of a Review takes no row from the terminals.
    #[test]
    fn the_way_back_fits_the_help_of_before() {
        let f = fixture();
        for width in [40, 80, 120] {
            let rows = |before: bool| {
                HELP_STATES
                    .iter()
                    .map(|&state| {
                        let marks = Marks {
                            alert: true,
                            review: true,
                            passed: false,
                        };
                        let count = Some("9, 9 com saída nova".to_string());
                        let mut line = help_text_for(&f.app, state, false, None, count, marks);
                        if before && !crate::bindings::WAITING_CHECKS_PLACES.contains(&state.0) {
                            line = line
                                .replace("b devolver ao Dev · ", "")
                                .replace("b devolver · ", "");
                        }
                        wrap_words(&line, width).len()
                    })
                    .max()
                    .unwrap()
            };
            assert_eq!(rows(false), rows(true), "{width} columns");
        }
    }

    #[test]
    fn usage_during_import_and_in_the_live_panel() {
        let (mut f, _) = with_running(&["proj"]);
        f.app.status = None;
        f.app.importing = true;
        let before = layout(&f.app, Rect::new(0, 0, 160, 30)).panel;
        let m = f.app.usage.motors.entry("claude".into()).or_default();
        m.total.calls = 1;
        m.total.input = Some(123);
        m.total.output = Some(45);
        m.total.cache = Some(67);
        m.total.peak = Some(190);
        let b = render_sized(&f.app, 160, 30);
        assert_has(&b, "Importando consumo");
        assert_has(&b, "↑123");
        assert_has(&b, "contexto 190");
        assert_eq!(layout(&f.app, Rect::new(0, 0, 160, 30)).panel, before);
    }

    #[test]
    fn review_empty_session_has_a_distinct_label() {
        let f = fixture();
        let db = Db::open(&f._tmp.path().join("nick.db")).unwrap();
        db.insert_project("auto_scrum", "p", "/p").unwrap();
        db.connection().execute_batch("INSERT INTO usage_sessions(engine,session_id,project_name,project_path,attribution,status,reader_version,read_at)
        VALUES('claude','empty','p','/p','none','ok',1,'t'),
        ('codex','broken','p','/p','none','unreadable',1,'t')").unwrap();
        let report = db.usage_report(NodeId::Project(1), None).unwrap();
        assert_eq!(
            compact_usage(&report.motors["claude"].total),
            "nenhuma chamada"
        );
        assert_eq!(compact_usage(&report.motors["codex"].total), "sem dados");
    }

    #[test]
    fn fractional_date() {
        assert_eq!(
            short_date("2026-12-21T14:55:18.184Z"),
            "2026-12-21 14:55 UTC"
        );
    }
    fn quality_fixture() -> Fixture {
        let (mut f, _) = with_tree();
        f.app.select(tnode(&f.app, "NS-1"));
        f.app.refresh_tree();
        let m = f.app.usage.motors.entry("claude".into()).or_default();
        m.quality.rounds.push(crate::quality::Round {
            at: "2026-12-21T14:55:18Z".into(),
            estimated: true,
            ..Default::default()
        });
        m.quality.rounds.push(crate::quality::Round {
            at: "2026-12-21T14:56:18Z".into(),
            approved: Some(true),
            severity: Some([0, 1, 0]),
            estimated: false,
            origins: None,
        });
        m.quality
            .stages
            .entry("review".into())
            .or_default()
            .interventions = Some(2);
        use crate::quality::{Alert, AlertKind};
        m.quality.alerts.push(Alert {
            active: true,
            kind: AlertKind::Tokens("Review".into()),
            factor: 2.,
            reason: "Review · 30 tokens acima de 2× a mediana de 8 tickets".into(),
        });
        m.quality.alerts.push(Alert {
            active: false,
            kind: AlertKind::Rework,
            factor: 2.,
            reason: "retrabalho · histórico pequeno: 5 de 8 tickets".into(),
        });
        f
    }
    #[test]
    fn quality_panel_at_both_widths() {
        let mut f = quality_fixture();
        for width in [40, 80] {
            f.app.dialog = None;
            let panel = render_sized(&f.app, width, 30);
            println!(
                "Painel {width}
{}",
                text(&panel)
            );
            assert_has(&panel, "Alerta:");
            assert_has(&panel, ">2×");
            assert_eq!(
                find(&panel, "Claude ·").unwrap().0,
                find(&panel, "Review (").unwrap().0 + 1
            );
        }
        f.app
            .usage
            .motors
            .get_mut("claude")
            .unwrap()
            .quality
            .alerts
            .clear();
        f.app.dialog = None;
        assert!(!text(&render_sized(&f.app, 80, 30)).contains("Alerta:"));
    }
    #[test]
    fn origin_metrics_at_both_widths() {
        for width in [40, 80] {
            let mut f = quality_fixture();
            f.app.dialog = Some(Dialog::Usage { scroll: 0 });
            let mut lines = Vec::new();
            quality_lines(&f.app, &mut lines);
            assert!(
                lines
                    .iter()
                    .any(|l| l == "Taxa de escape: sem dados · sem marca 1")
            );
            let second = f
                .app
                .usage
                .motors
                .get_mut("claude")
                .unwrap()
                .quality
                .rounds
                .pop()
                .unwrap();
            f.app
                .usage
                .motors
                .entry("codex".into())
                .or_default()
                .quality
                .rounds
                .push(crate::quality::Round {
                    origins: Some([2, 3]),
                    severity: Some([6, 0, 0]),
                    ..second
                });
            let b = render_sized(&f.app, width, 70);
            println!("{}", text(&b));
            let mut lines = Vec::new();
            quality_lines(&f.app, &mut lines);
            assert!(lines.iter().any(|l| l.ends_with("escapou 2, correção 3")));
            for word in ["escapou", "40%", "correção 3"] {
                assert_has(&b, word);
            }
            let mut f = fixture();
            f.app.select(NodeId::Project(1));
            f.app.dialog = Some(Dialog::Usage { scroll: 0 });
            use crate::variants::{Arm, Sample, Section};
            let mut marked = Arm {
                name: "com marcas".into(),
                ..Default::default()
            };
            marked.samples.push(Sample {
                later: Some(6),
                origins: crate::quality::Origins {
                    escaped: 2,
                    introduced: 3,
                    unmarked: 1,
                },
                ..Default::default()
            });
            let section = f
                .app
                .usage
                .variants
                .origins
                .entry("codex".into())
                .or_default();
            section.mixed = 1;
            section.section = Section::compare([(Some(1), marked)].into());
            let b = render_sized(&f.app, width, 70);
            println!("{}", text(&b));
            for word in [
                "Origem dos",
                "sem marcas",
                "com marcas",
                "mediana 6",
                "40%",
                "mistos",
            ] {
                assert_has(&b, word);
            }
        }
    }
    #[test]
    fn quality_ticket_at_both_widths() {
        let mut f = quality_fixture();
        for width in [40, 80] {
            f.app.dialog = Some(Dialog::Usage { scroll: 0 });
            let b = render_sized(&f.app, width, 46);
            println!(
                "Ticket {width}
{}",
                text(&b)
            );
            for word in [
                "Qualidade",
                "estimado",
                "aprovado",
                "Alertas",
                "histórico",
                "intervenções",
                "sem dados",
            ] {
                assert_has(&b, word);
            }
        }
    }
    #[test]
    fn quality_project_at_both_widths() {
        let mut f = fixture();
        f.app.select(NodeId::Project(1));
        f.app.usage.baseline.insert(
            ("claude".into(), "review".into()),
            crate::quality::Baseline {
                sessions: 12,
                done: 8,
                first: "2026-12-01".into(),
                last: "2026-12-21".into(),
                tokens: vec![10, 20],
                rounds: vec![1, 2],
            },
        );
        f.app
            .usage
            .baseline
            .insert(("codex".into(), String::new()), Default::default());
        f.app.dialog = Some(Dialog::Usage { scroll: 0 });
        for width in [40, 80] {
            let b = render_sized(&f.app, width, 40);
            println!(
                "Projeto {width}
{}",
                text(&b)
            );
            assert_has(&b, "Linha de base");
            assert_has(&b, "1.5");
            assert_has(&b, "sem etapa");
        }
    }
    #[test]
    fn usage_at_both_widths() {
        let mut f = fixture();
        for node in [
            NodeId::Project(1),
            NodeId::Epic(1),
            NodeId::Ticket(1),
            NodeId::Agent(1),
        ] {
            f.app.select(node);
            f.app.dialog = Some(Dialog::Usage { scroll: 0 });
            assert_has(&render_sized(&f.app, 80, 24), "sem dados");
            let m = f.app.usage.motors.entry("claude".into()).or_default();
            m.total.calls = 1;
            m.total.input = Some(12);
            m.total.partial = true;
            m.total.cache = Some(1450);
            m.total.peak = Some(1462);
            m.total.models.insert("modelo A".into());
            m.first = "2026-12-21T08:00:00Z".into();
            m.last = m.first.clone();
            m.sessions.insert("sessão 1".into(), m.total.clone());
            m.tickets.insert("NS-90".into(), m.total.clone());
            m.agents
                .insert("#1 nick · Dev · NS-90".into(), m.total.clone());
            m.stages.insert("development".into(), m.total.clone());
            if matches!(node, NodeId::Ticket(_)) {
                f.app.usage.label = "em andamento".into();
            }
            f.app.usage.quotas.push((
                "codex".into(),
                crate::usage::QuotaSample {
                    window_minutes: 10080,
                    used_percent: 32.,
                    sampled_at: "2026-12-21T08:10:00Z".into(),
                    resets_at: i64::MAX,
                },
            ));
            f.app.usage.quotas.push((
                "claude".into(),
                crate::usage::QuotaSample {
                    window_minutes: 300,
                    used_percent: 4.,
                    sampled_at: "2026-01-01T00:00:00Z".into(),
                    resets_at: 1,
                },
            ));
            for width in [40, 80] {
                let b = render_sized(&f.app, width, 40);
                for value in [
                    "Consumo",
                    "Claude e Codex",
                    "(parcial)",
                    "sem dados recentes",
                    "12",
                ] {
                    assert_has(&b, value)
                }
                assert!(!text(&b).contains("4%"));
                assert_has(&b, "32%");
            }
        }
    }
    fn fixture() -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let db = Db::open(&tmp.path().join("nick.db")).unwrap();
        let app = App::new(db, None, None);
        Fixture { _tmp: tmp, app }
    }

    fn project(id: i64, name: &str, path: &str) -> Project {
        Project {
            id,
            name: name.into(),
            path: PathBuf::from(path),
            created_at: "2026-11-17T00:00:00Z".into(),
        }
    }

    fn render(app: &App) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        terminal.backend().buffer().clone()
    }

    /// The rows of the buffer as text, one line per row, trailing spaces removed.
    fn text(buffer: &Buffer) -> String {
        let area = buffer.area;
        (0..area.height)
            .map(|y| {
                let line: String = (0..area.width)
                    .map(|x| buffer[(x, y)].symbol().to_string())
                    .collect();
                line.trim_end().to_string()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The row index where `needle` appears, and its column.
    fn find(buffer: &Buffer, needle: &str) -> Option<(u16, u16)> {
        text(buffer).lines().enumerate().find_map(|(y, line)| {
            line.find(needle).map(|byte| {
                let x = line[..byte].chars().count();
                (y as u16, x as u16)
            })
        })
    }

    fn assert_has(buffer: &Buffer, needle: &str) {
        assert!(
            find(buffer, needle).is_some(),
            "{needle:?} not on the screen:\n{}",
            text(buffer)
        );
    }

    /// The last row with text (NS-54: the help may keep more than one empty row below it).
    fn last_line(buffer: &Buffer) -> String {
        text(buffer)
            .trim_end()
            .lines()
            .last()
            .unwrap_or("")
            .to_string()
    }

    #[test]
    fn the_status_message_is_shown_above_the_help() {
        let mut f = fixture();
        f.app.status = Some("A pasta x não existe.".into());
        let buffer = render(&f.app);
        let lines: Vec<String> = text(&buffer).lines().map(str::to_string).collect();
        let help = help_lines(&f.app, 100).len();
        assert_eq!(
            lines[lines.len() - 1 - help].trim(),
            "A pasta x não existe."
        );
    }

    /// A status longer than the screen wraps (NS-32: decision of the user), above the help line:
    /// none of it is cut. A short one still takes one row.
    #[test]
    fn a_long_status_message_wraps_above_the_help() {
        let mut f = fixture();
        let message = "Projeto indisponível: [indisponível: sem .nick/nick.conf]. Os tickets só \
                       abrem com a pasta e o .nick/nick.conf no lugar.";
        assert!(message.chars().count() > 100);
        f.app.status = Some(message.into());
        let buffer = render(&f.app);
        let lines: Vec<String> = text(&buffer).lines().map(str::to_string).collect();
        // The help of the module takes two rows at 100 columns (NS-38).
        let help = help_lines(&f.app, 100);
        assert_eq!(help.len(), 2);
        let n = lines.len() - help.len() + 1;
        assert_eq!(lines[n - 1].trim(), help[0]);
        assert_eq!(
            format!("{} {}", lines[n - 3].trim(), lines[n - 2].trim()),
            message,
            "two rows, word wrapped"
        );
        assert!(lines[n - 4].contains('┗'), "the tree ends right above");
        // A word longer than the width is broken, not lost.
        let long = format!("Esse projeto já está cadastrado: /{}.", "x".repeat(150));
        f.app.status = Some(long.clone());
        let buffer = render(&f.app);
        let lines: Vec<String> = text(&buffer).lines().map(str::to_string).collect();
        let n = lines.len() - help.len() + 1;
        let joined: String = lines[n - 4..n - 1]
            .iter()
            .map(|l| l.trim())
            .collect::<Vec<_>>()
            .join("");
        assert_eq!(joined.replace(' ', ""), long.replace(' ', ""));
    }

    #[test]
    fn wrap_words_breaks_at_spaces_and_splits_long_words() {
        assert_eq!(wrap_words("abc def ghi", 7), ["abc def", "ghi"]);
        assert_eq!(wrap_words("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap_words("curto", 80), ["curto"]);
        assert_eq!(wrap_words("", 10), [""]);
        assert_eq!(wrap_words("é ção", 3), ["é", "ção"]);
    }

    #[test]
    fn the_text_field_shows_the_label_and_what_was_typed() {
        let mut f = fixture();
        f.app.dialog = Some(Dialog::AddPath {
            input: "~/proj q".into(),
        });
        let buffer = render(&f.app);
        assert_has(&buffer, "Caminho da pasta do projeto:");
        assert_has(&buffer, "~/proj q");
        assert_eq!(last_line(&buffer).trim(), "Enter confirmar · Esc cancelar");
    }

    /// A path longer than the box scrolls: its end stays visible on one line, after a "…",
    /// with the cursor right after it (review NS-31, P5).
    #[test]
    fn a_long_path_in_the_text_field_keeps_its_end_and_the_cursor_visible() {
        let mut f = fixture();
        let path = format!("/home/u/{}/fim-do-caminho", "x".repeat(97));
        assert_eq!(path.chars().count(), 120);
        f.app.dialog = Some(Dialog::AddPath {
            input: path.clone(),
        });
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| draw(frame, &f.app)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let (label_y, label_x) = find(&buffer, "Caminho da pasta do projeto:").unwrap();
        let line = text(&buffer)
            .lines()
            .nth(usize::from(label_y) + 1)
            .unwrap()
            .to_string();
        let inside: String = line.chars().skip(usize::from(label_x)).collect();
        let inside = inside.split('┃').next().unwrap().trim_end().to_string();
        assert!(inside.starts_with('…'), "{inside:?}");
        assert!(inside.ends_with("/fim-do-caminho"), "{inside:?}");
        assert!(path.ends_with(&inside[inside.char_indices().nth(1).unwrap().0..]));
        // The next row is the bottom border: nothing wrapped.
        let below = text(&buffer)
            .lines()
            .nth(usize::from(label_y) + 2)
            .unwrap()
            .to_string();
        assert!(below.contains('┗'), "{below:?}");
        let width = u16::try_from(inside.chars().count()).unwrap();
        assert!(terminal.backend().cursor_visible(), "the cursor is shown");
        terminal
            .backend_mut()
            .assert_cursor_position((label_x + width, label_y + 1));
        // A short one is shown whole, without the "…".
        f.app.dialog = Some(Dialog::AddPath {
            input: "~/p".into(),
        });
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| draw(frame, &f.app)).unwrap();
        terminal
            .backend_mut()
            .assert_cursor_position((label_x + 3, label_y + 1));
        assert_has(terminal.backend().buffer(), "~/p");
        assert!(find(terminal.backend().buffer(), "…").is_none());
    }

    /// A config form (NS-82) of `mode` for `/w/p`, with the defaults of the registry.
    fn config_form(mode: ConfigMode, missing: Vec<&'static str>) -> ConfigForm {
        let values = config::NICK_KEYS
            .iter()
            .map(|k| k.default.to_string())
            .collect();
        ConfigForm::new(
            PathBuf::from("/w/p"),
            None,
            mode,
            values,
            missing,
            Vec::new(),
        )
    }

    fn render_sized(app: &App, width: u16, height: u16) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        terminal.backend().buffer().clone()
    }

    /// The create form: the file, each field as `<label> (<KEY>)` (bold in focus), a toggle as
    /// the choice true/false, the tree of `.nick/` (D5), the buttons, the comment of the key in
    /// focus and the help of the form.
    #[test]
    fn the_create_form_shows_the_fields_the_tree_the_buttons_and_the_comment() {
        let mut f = fixture();
        f.app.dialog = Some(Dialog::Config(Box::new(config_form(
            ConfigMode::Create,
            Vec::new(),
        ))));
        let buffer = render_sized(&f.app, 120, 80);
        assert_has(&buffer, " Criar configuração ");
        assert_has(&buffer, "/w/p/.nick/nick.conf");
        let first = &config::NICK_KEYS[0];
        let label = format!("{} ({}):", first.label, first.name);
        let (y, x) = find(&buffer, &label).unwrap();
        assert!(
            buffer[(x, y)].modifier.contains(Modifier::BOLD),
            "focus in bold"
        );
        let second = &config::NICK_KEYS[1];
        let (y, x) = find(&buffer, &format!("{} ({}):", second.label, second.name)).unwrap();
        assert!(!buffer[(x, y)].modifier.contains(Modifier::BOLD));
        assert_has(&buffer, "(•) true   ( ) false");
        assert_has(&buffer, "( ) true   (•) false");
        for row in CONFIG_TREE_LINES {
            assert_has(&buffer, row.trim_start());
        }
        assert_has(&buffer, "[ Salvar ]");
        assert_has(&buffer, "[ Cancelar ]");
        let comment = first.comment.lines().next().unwrap();
        assert_has(
            &buffer,
            comment.chars().take(40).collect::<String>().as_str(),
        );
        assert_eq!(
            last_line(&buffer).trim(),
            "↑/↓/Tab trocar de campo · Espaço/←/→ alternar true/false · Enter próximo/acionar · \
             Esc cancelar"
        );
    }

    /// The update form: the new keys on top and their labels in yellow, a notice and not an
    /// error (what the form shows in them is their default, so saving is enough); the edit has
    /// none.
    #[test]
    fn the_update_form_shows_the_new_keys_in_yellow() {
        let mut f = fixture();
        let missing = vec!["JIRA_URL", "SENTRY_ENABLED"];
        f.app.dialog = Some(Dialog::Config(Box::new(config_form(
            ConfigMode::Update,
            missing.clone(),
        ))));
        let buffer = render_sized(&f.app, 120, 80);
        assert_has(&buffer, " Atualizar configuração ");
        let warning = "Chaves novas: JIRA_URL, SENTRY_ENABLED. O que aparece nelas é o padrão";
        let (y, x) = find(&buffer, warning).unwrap();
        assert_eq!(buffer[(x, y)].fg, Color::Yellow);
        assert_has(
            &buffer,
            "é só salvar para acrescentá-las no fim do arquivo.",
        );
        for key in config::NICK_KEYS {
            let (y, x) = find(&buffer, &format!("({}):", key.name)).unwrap();
            let yellow = buffer[(x, y)].fg == Color::Yellow;
            assert_eq!(yellow, missing.contains(&key.name), "{}", key.name);
            assert_ne!(buffer[(x, y)].fg, Color::Red, "{}", key.name);
        }
        assert!(
            find(&buffer, "Estrutura do nick em .nick/:").is_none(),
            "only on create"
        );
        let mut f = fixture();
        f.app.dialog = Some(Dialog::Config(Box::new(config_form(
            ConfigMode::Edit,
            Vec::new(),
        ))));
        let buffer = render_sized(&f.app, 120, 80);
        assert_has(&buffer, " Editar configuração ");
        assert!(find(&buffer, "Chaves novas").is_none());
    }

    /// An empty text field of a key with a note shows the note, dim, in place of the value: what
    /// leaving it empty does. Typing hides it; a key without a note shows nothing; a narrow form
    /// cuts it with "…" in the one row of the value.
    #[test]
    fn an_empty_text_field_shows_the_note_of_its_key() {
        let key = registry_key("ALERT_FACTOR");
        assert!(!key.note.is_empty());
        let index = config::NICK_KEYS
            .iter()
            .position(|k| k.name == key.name)
            .unwrap();
        let mut f = fixture();
        let mut form = config_form(ConfigMode::Update, vec!["ALERT_FACTOR"]);
        form.focus = index;
        f.app.dialog = Some(Dialog::Config(Box::new(form)));
        let buffer = render_sized(&f.app, 120, 50);
        println!("Formulário de atualização, 120 colunas\n{}", text(&buffer));
        let start: String = key.note.chars().take(40).collect();
        let (y, x) = find(&buffer, &start).unwrap();
        assert!(buffer[(x, y)].modifier.contains(Modifier::DIM));
        let (label, _) = find(&buffer, &format!("({}):", key.name)).unwrap();
        assert_eq!(y, label + 1, "in the row of the value");
        let stack = registry_key("STACK_DESCRIPTION");
        assert!(stack.note.is_empty());
        let mut form = config_form(ConfigMode::Edit, Vec::new());
        form.values[index] = "3".into();
        form.focus = index;
        f.app.dialog = Some(Dialog::Config(Box::new(form)));
        let buffer = render_sized(&f.app, 120, 80);
        assert!(find(&buffer, &start).is_none(), "a value hides it");
        let mut form = config_form(ConfigMode::Edit, Vec::new());
        form.focus = index;
        f.app.dialog = Some(Dialog::Config(Box::new(form)));
        let buffer = render_sized(&f.app, 50, 40);
        println!("Formulário de edição, 50 colunas\n{}", text(&buffer));
        let short: String = key.note.chars().take(20).collect();
        let (y, _) = find(&buffer, &short).unwrap();
        let row: String = (0..50).map(|x| buffer[(x, y)].symbol()).collect();
        assert!(row.contains('…'), "{row}");
    }

    /// A small terminal scrolls the fields: the field in focus, the note and the buttons are
    /// always shown, with the cursor at the end of the text in focus.
    #[test]
    fn a_small_terminal_scrolls_to_the_field_in_focus() {
        let mut f = fixture();
        let mut form = config_form(ConfigMode::Create, Vec::new());
        let last_text = config::NICK_KEYS
            .iter()
            .rposition(|k| !config::is_toggle(k.name))
            .unwrap();
        form.focus = last_text;
        form.values[last_text] = "abc".into();
        form.note = Some(config::ANSWER_REFUSAL.into());
        f.app.dialog = Some(Dialog::Config(Box::new(form)));
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| draw(frame, &f.app)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let key = &config::NICK_KEYS[last_text];
        let (y, x) = find(&buffer, &format!("({}):", key.name)).unwrap();
        assert!(buffer[(x, y)].modifier.contains(Modifier::BOLD));
        let first = &config::NICK_KEYS[0];
        assert!(
            find(&buffer, &format!("({}):", first.name)).is_none(),
            "scrolled"
        );
        assert_has(&buffer, "[ Salvar ]");
        assert_has(
            &buffer,
            config::ANSWER_REFUSAL
                .chars()
                .take(30)
                .collect::<String>()
                .as_str(),
        );
        let (vy, vx) = find(&buffer, "abc").unwrap();
        assert_eq!((vy, vx), (y + 1, vx));
        terminal.backend_mut().assert_cursor_position((vx + 3, vy));
        // Focus on a button: the buttons stay.
        if let Some(Dialog::Config(form)) = f.app.dialog.as_mut() {
            form.focus = form.save_index() + 1;
        }
        let buffer = render(&f.app);
        let (y, x) = find(&buffer, "[ Cancelar ]").unwrap();
        assert!(buffer[(x, y)].modifier.contains(Modifier::REVERSED));
    }

    /// The comment of the key in focus is shown on a common terminal too (100x30): the fields
    /// scroll to leave it some rows, never the other way round.
    #[test]
    fn the_comment_of_the_field_in_focus_is_shown_on_a_common_terminal() {
        let mut f = fixture();
        f.app.dialog = Some(Dialog::Config(Box::new(config_form(
            ConfigMode::Create,
            Vec::new(),
        ))));
        let buffer = render(&f.app);
        let first = config::NICK_KEYS[0].comment.lines().next().unwrap();
        assert_has(&buffer, first.chars().take(40).collect::<String>().as_str());
        assert_has(&buffer, "[ Salvar ]");
        assert_has(&buffer, &format!("({}):", config::NICK_KEYS[0].name));
    }

    /// The text of each row of `lines`.
    fn row_texts(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect()
            })
            .collect()
    }

    /// The key of the registry named `name`.
    fn registry_key(name: &str) -> &'static config::Key {
        config::NICK_KEYS.iter().find(|k| k.name == name).unwrap()
    }

    /// The comment flows as paragraphs at the width of the form, not at the line breaks of its
    /// source (validation of the NS-82: the JIRA_URL showed "… O" / "nick" / "monta …").
    #[test]
    fn the_comment_is_reflowed_to_the_width_of_the_form() {
        let jira = registry_key("JIRA_URL");
        let joined = jira.comment.split('\n').collect::<Vec<_>>().join(" ");
        let rows = comment_rows(jira.comment, 88);
        assert_eq!(rows, wrap_words(&joined, 88));
        assert!(!rows.iter().any(|row| row == "nick"), "{rows:?}");
    }

    /// An indented line (an example, an item of a list) starts a row of its own and keeps its
    /// indentation; the next line not indented starts a new paragraph.
    #[test]
    fn an_indented_line_of_the_comment_keeps_its_row_and_its_indentation() {
        assert_eq!(
            comment_rows("Exemplo:\n  A=\"x y\"\nDepois\ncontinua.", 40),
            ["Exemplo:", "  A=\"x y\"", "Depois continua."]
        );
    }

    /// Every comment of the registry, at any width: all its text, in order (a word wider than the
    /// form is split in rows), and no row wider than the form.
    #[test]
    fn every_comment_fits_the_form_with_all_its_words() {
        for key in config::NICK_KEYS {
            for width in [30u16, 60, 88, 120] {
                let rows = comment_rows(key.comment, width);
                for row in &rows {
                    assert!(
                        Span::raw(row.as_str()).width() <= usize::from(width),
                        "{} at {width}: {row:?}",
                        key.name
                    );
                }
                let shown: String = rows.concat().split_whitespace().collect();
                let source: String = key.comment.split_whitespace().collect();
                assert_eq!(shown, source, "{} at {width}", key.name);
            }
        }
    }

    /// A comment that does not fit ends with "…" (validation of the NS-82: the JAIL_ALLOW_HOSTS
    /// was cut at 4 of its rows with no sign); one that fits has no "…".
    #[test]
    fn a_comment_cut_ends_with_an_ellipsis() {
        let mut form = config_form(ConfigMode::Create, Vec::new());
        form.focus = config::NICK_KEYS
            .iter()
            .position(|k| k.name == "JAIL_ALLOW_HOSTS")
            .unwrap();
        let (lines, _) = config_form_lines(&form, 88, 26);
        let rows = row_texts(&lines);
        let last = rows.last().unwrap();
        assert!(last.ends_with('…'), "{rows:#?}");
        assert!(Span::raw(last.as_str()).width() <= 88, "{last:?}");
        let (lines, _) = config_form_lines(&form, 88, 200);
        let rows = row_texts(&lines);
        assert!(!rows.last().unwrap().ends_with('…'), "{rows:#?}");
        assert!(rows.last().unwrap().contains("README."), "{rows:#?}");
    }

    /// The window of the fields holds whole fields at any height: a label on the screen always
    /// has its value below it (a toggle, its choice).
    #[test]
    fn the_form_never_cuts_a_field_in_half() {
        let mut f = fixture();
        f.app.dialog = Some(Dialog::Config(Box::new(config_form(
            ConfigMode::Create,
            Vec::new(),
        ))));
        for height in 16..60 {
            let buffer = render_sized(&f.app, 100, height);
            let rows: Vec<String> = text(&buffer).lines().map(String::from).collect();
            for key in config::NICK_KEYS
                .iter()
                .filter(|k| config::is_toggle(k.name))
            {
                if let Some((y, _)) = find(&buffer, &format!("({}):", key.name)) {
                    assert!(
                        rows[usize::from(y) + 1].contains("true   ("),
                        "height {height}: {} cut\n{}",
                        key.name,
                        text(&buffer)
                    );
                }
            }
        }
    }

    /// A project whose config lacks keys: the red suffix on its node and the red line of its
    /// panel; none without missing keys.
    #[test]
    fn a_config_with_missing_keys_is_red_on_the_node_and_the_panel() {
        let mut f = fixture();
        f.app.rows = vec![Row {
            project: project(1, "alfa", "/w/alfa"),
            availability: Availability::Available,
            jira_url: None,
            jail: None,
            missing: vec!["JIRA_URL", "TDD_ENABLED"],
            instructions_alert: None,
        }];
        f.app.tree.open(MODULE);
        f.app.relayout();
        f.app.select(NodeId::Project(1));
        let buffer = render(&f.app);
        let (y, x) = find(&buffer, "· atualizar configuração").unwrap();
        assert_eq!(buffer[(x, y)].fg, Color::Red);
        // The panel may wrap it: compare the screen without line breaks nor borders.
        let (y, x) = find(&buffer, "Configuração desatualizada").unwrap();
        assert_eq!(buffer[(x, y)].fg, Color::Red);
        let flat: String = text(&buffer)
            .lines()
            .map(|l| {
                l.replace(['│', '┃'], " ")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            flat.contains(
                "Configuração desatualizada: faltam JIRA_URL, TDD_ENABLED. Tecla c: atualizar."
            ),
            "{}",
            text(&buffer)
        );
        f.app.rows[0].missing.clear();
        let buffer = render(&f.app);
        assert!(find(&buffer, "atualizar configuração").is_none());
        assert!(find(&buffer, "desatualizada").is_none());
    }

    #[test]
    fn the_alert_shows_the_full_config_path_and_both_buttons() {
        let mut f = fixture();
        let dir = format!("/home/u/{}/projeto", "muito-longo".repeat(8));
        f.app.dialog = Some(Dialog::NeedsConfig {
            dir: PathBuf::from(&dir),
            focus: Button::Cancel,
        });
        let buffer = render(&f.app);
        assert_has(&buffer, "Esta pasta não tem a configuração do nick.");
        // The path may wrap: compare the screen without line breaks nor borders.
        let flat: String = text(&buffer)
            .lines()
            .map(|l| l.replace(['│', '┃'], "").trim().to_string())
            .collect();
        assert!(
            flat.contains(&format!("{dir}/.nick/nick.conf")),
            "full path:\n{}",
            text(&buffer)
        );
        assert_has(&buffer, "Criar configuração");
        assert_has(&buffer, "Cancelar");
        // The focused button is reversed, the other is not.
        let (y, x) = find(&buffer, "Cancelar").unwrap();
        assert!(buffer[(x, y)].modifier.contains(Modifier::REVERSED));
        let (y, x) = find(&buffer, "Criar configuração").unwrap();
        assert!(!buffer[(x, y)].modifier.contains(Modifier::REVERSED));
        assert_eq!(
            last_line(&buffer).trim(),
            "←/→/Tab escolher · Enter acionar · Esc cancelar"
        );
    }

    #[test]
    fn the_removal_confirmation_names_the_project_and_s_n() {
        let mut f = fixture();
        f.app.dialog = Some(Dialog::ConfirmRemove {
            project: project(1, "alfa", "/w/alfa"),
            tickets: 0,
            agents: 0,
            live: 0,
            epics: 0,
        });
        let buffer = render(&f.app);
        let flat = flat(&buffer);
        assert!(
            flat.contains(
                "Remover o projeto alfa (/w/alfa) do nick? Os arquivos do projeto não são \
                 tocados. (s/N)"
            ),
            "{flat}"
        );
        assert_eq!(
            last_line(&buffer).trim(),
            "s remover · qualquer outra tecla cancela"
        );
    }

    // ---- tickets (NS-32) ----

    fn ticket(id: i64, key: &str, title: &str, provisional: bool, hidden: bool) -> Ticket {
        Ticket {
            id,
            project_id: 1,
            key: key.into(),
            is_provisional: provisional,
            title: title.into(),
            created_at: "2026-11-18T00:00:00Z".into(),
            hidden_at: hidden.then(|| "2026-11-18T01:00:00Z".into()),
            stage: "po".into(),
            epic_id: None,
        }
    }

    /// The text of the dialog box, without borders, as one line.
    fn flat(buffer: &Buffer) -> String {
        text(buffer)
            .lines()
            .map(|l| l.replace(['│', '┃'], "").trim().to_string())
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn the_new_ticket_dialog_has_both_fields_and_the_cursor_on_the_focused_one() {
        let mut f = fixture();
        for (focus, typed) in [
            (TicketField::Title, "Meu título"),
            (TicketField::JiraId, "NS-12"),
        ] {
            f.app.dialog = Some(Dialog::NewTicket {
                project_id: 1,
                item: NewItem::Ticket { epic_id: None },
                title: "Meu título".into(),
                jira_id: "NS-12".into(),
                focus,
            });
            let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
            terminal.draw(|frame| draw(frame, &f.app)).unwrap();
            let buffer = terminal.backend().buffer().clone();
            assert_has(&buffer, "Novo ticket");
            assert_has(&buffer, "Título:");
            assert_has(
                &buffer,
                "ID do Jira (opcional; vazio gera um ID provisório):",
            );
            let (y, x) = find(&buffer, typed).unwrap();
            let width = u16::try_from(typed.chars().count()).unwrap();
            assert!(terminal.backend().cursor_visible());
            terminal
                .backend_mut()
                .assert_cursor_position((x + width, y));
            assert_eq!(
                last_line(&buffer).trim(),
                "Tab trocar de campo · Enter confirmar · Esc cancelar"
            );
        }
    }

    #[test]
    fn the_edit_title_dialog_shows_the_fixed_id_and_the_cursor() {
        let mut f = fixture();
        f.app.dialog = Some(Dialog::EditTitle {
            ticket: ticket(1, "NS-1", "Velho", false, false),
            input: "Novo".into(),
        });
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| draw(frame, &f.app)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        assert_has(&buffer, "Editar título");
        assert_has(&buffer, "ID: NS-1");
        assert_has(&buffer, "Título:");
        let (y, x) = find(&buffer, "Novo").unwrap();
        terminal.backend_mut().assert_cursor_position((x + 4, y));
        assert_eq!(last_line(&buffer).trim(), "Enter confirmar · Esc cancelar");
    }

    #[test]
    fn the_hide_confirmation_names_the_ticket_and_s_n() {
        let mut f = fixture();
        f.app.dialog = Some(Dialog::ConfirmHide {
            ticket: ticket(1, "NS-1", "Corrigir", false, false),
        });
        let buffer = render(&f.app);
        assert!(
            flat(&buffer).contains(
                "Ocultar o ticket NS-1 — Corrigir? Ele continua no banco e pode ser \
                 restaurado. (s/N)"
            ),
            "{}",
            flat(&buffer)
        );
        assert_eq!(
            last_line(&buffer).trim(),
            "s ocultar · qualquer outra tecla cancela"
        );
    }

    #[test]
    fn the_removal_confirmation_counts_one_or_more_tickets() {
        let mut f = fixture();
        for (tickets, sentence) in [
            (1, "O ticket dele será apagado do banco."),
            (
                3,
                "Os 3 tickets dele (inclusive os ocultos) serão apagados do banco.",
            ),
        ] {
            f.app.dialog = Some(Dialog::ConfirmRemove {
                project: project(1, "alfa", "/w/alfa"),
                tickets,
                agents: 0,
                live: 0,
                epics: 0,
            });
            let buffer = render(&f.app);
            assert!(
                flat(&buffer).contains(&format!(
                    "Remover o projeto alfa (/w/alfa) do nick? Os arquivos do projeto não são \
                     tocados. {sentence} (s/N)"
                )),
                "{}",
                flat(&buffer)
            );
        }
    }

    /// NS-38 (decision of the user): the agents go with the project. The live ones of this nick
    /// are ended; every record (the ended ones too) leaves the database.
    #[test]
    fn the_removal_confirmation_says_which_agents_go_with_the_project() {
        let mut f = fixture();
        for (tickets, agents, live, sentence) in [
            (
                1,
                1,
                1,
                "O agente vivo dele neste nick será encerrado. O ticket dele será apagado do \
                 banco. O agente registrado dele será apagado do banco.",
            ),
            (
                3,
                4,
                2,
                "Os 2 agentes vivos dele neste nick serão encerrados. Os 3 tickets dele \
                 (inclusive os ocultos) serão apagados do banco. Os 4 agentes registrados dele \
                 (inclusive os parados e os arquivados) serão apagados do banco.",
            ),
            (
                2,
                3,
                0,
                "Os 2 tickets dele (inclusive os ocultos) serão apagados do banco. Os 3 agentes \
                 registrados dele (inclusive os parados e os arquivados) serão apagados do banco.",
            ),
        ] {
            f.app.dialog = Some(Dialog::ConfirmRemove {
                project: project(1, "alfa", "/w/alfa"),
                tickets,
                agents,
                live,
                epics: 0,
            });
            let buffer = render(&f.app);
            assert!(
                flat(&buffer).contains(&format!(
                    "Remover o projeto alfa (/w/alfa) do nick? Os arquivos do projeto não são \
                     tocados. {sentence} (s/N)"
                )),
                "{}",
                flat(&buffer)
            );
        }
    }

    #[test]
    fn control_characters_are_shown_as_question_marks() {
        let mut f = fixture();
        f.app.rows = vec![Row {
            project: project(1, "a\x1b[2Jb", "/w/a\x1b[2Jb"),
            availability: Availability::DirMissing,
            jira_url: None,
            jail: None,
            missing: Vec::new(),
            instructions_alert: None,
        }];
        f.app.tree.open(MODULE);
        f.app.relayout();
        f.app.select(NodeId::Project(1));
        f.app.status = Some("A pasta x\ny não existe.".into());
        let buffer = render(&f.app);
        assert_has(&buffer, "a?[2Jb  [indisponível");
        assert_has(&buffer, "Projeto a?[2Jb");
        assert_has(&buffer, "Caminho: /w/a?[2Jb");
        assert_has(&buffer, "A pasta x?y não existe.");
        f.app.dialog = Some(Dialog::AddPath {
            input: "a\tb".into(),
        });
        assert_has(&render(&f.app), "a?b");
    }

    #[test]
    fn a_tiny_terminal_does_not_panic() {
        let mut f = fixture();
        f.app.dialog = Some(Dialog::NeedsConfig {
            dir: PathBuf::from("/x"),
            focus: Button::CreateConfig,
        });
        for (w, h) in [(1, 1), (5, 3), (20, 4)] {
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            terminal.draw(|frame| draw(frame, &f.app)).unwrap();
        }
    }

    // ---- agents (NS-33) ----

    /// The panel of an agent over a 100x30 screen, with the focus. Its border (NS-37) takes
    /// the first and the last row and column: the header is on row 1, from column 1.
    fn render_agent(
        name: &str,
        title: Option<&str>,
        jail: bool,
        screen: Option<&vt100::Screen>,
    ) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal
            .draw(|frame| draw_agent(frame, frame.area(), name, title, jail, true, screen))
            .unwrap();
        terminal.backend().buffer().clone()
    }

    /// The row `y` of `buffer` inside the border of the panel (NS-37): from column 1, without
    /// the right side, trailing spaces removed.
    fn inside_row(buffer: &Buffer, y: u16) -> String {
        let width = usize::from(buffer.area.width);
        let row = text(buffer)
            .lines()
            .nth(usize::from(y))
            .unwrap_or("")
            .to_string();
        let inner: String = row.chars().skip(1).take(width.saturating_sub(2)).collect();
        inner.trim_end().to_string()
    }

    #[test]
    fn the_agent_header_in_the_jail() {
        let buffer = render_agent("proj · Dev · NS-1", None, true, None);
        assert_eq!(inside_row(&buffer, 1), "proj · Dev · NS-1 · na jail");
        let (y, x) = find(&buffer, "na jail").unwrap();
        assert_ne!(buffer[(x, y)].fg, Color::Red);
        assert!(find(&buffer, "FORA DA JAIL").is_none());
    }

    #[test]
    fn the_agent_header_out_of_the_jail_is_red_and_bold() {
        let buffer = render_agent("proj · Dev · NS-1", None, false, None);
        assert_eq!(
            inside_row(&buffer, 1),
            "proj · Dev · NS-1 · FORA DA JAIL: o agente roda direto no seu shell."
        );
        let (y, x) = find(&buffer, "FORA DA JAIL").unwrap();
        let end = x + "FORA DA JAIL: o agente roda direto no seu shell"
            .chars()
            .count() as u16;
        for column in x..end {
            assert_eq!(buffer[(column, y)].fg, Color::Red, "column {column}");
            assert!(buffer[(column, y)].modifier.contains(Modifier::BOLD));
        }
    }

    /// NS-63: the title of the ticket (or of the epic) between the key and the warning.
    #[test]
    fn the_agent_header_has_the_title_in_the_jail() {
        let buffer = render_agent("proj · Dev · NS-1", Some("Título do ticket"), true, None);
        assert_eq!(
            inside_row(&buffer, 1),
            "proj · Dev · NS-1 · Título do ticket · na jail"
        );
        let (y, x) = find(&buffer, "Título").unwrap();
        assert_eq!(buffer[(x, y)].fg, Color::Reset);
        assert_eq!(inside_row(&buffer, 2), "", "no row more for the title");
    }

    /// NS-63: out of the jail, only the warning is red and bold, the title is not.
    #[test]
    fn the_agent_header_has_the_title_out_of_the_jail_and_only_the_warning_is_red() {
        let buffer = render_agent("proj · Dev · NS-1", Some("Título do ticket"), false, None);
        assert_eq!(
            inside_row(&buffer, 1),
            "proj · Dev · NS-1 · Título do ticket · FORA DA JAIL: o agente roda direto no seu \
             shell."
        );
        let (y, x) = find(&buffer, "Título do ticket").unwrap();
        for column in x..x + "Título do ticket · ".chars().count() as u16 {
            assert_eq!(buffer[(column, y)].fg, Color::Reset, "column {column}");
            assert!(!buffer[(column, y)].modifier.contains(Modifier::BOLD));
        }
        let (y, x) = find(&buffer, "FORA DA JAIL").unwrap();
        let end = x + OFF_JAIL.chars().count() as u16;
        for column in x..end {
            assert_eq!(buffer[(column, y)].fg, Color::Red, "column {column}");
            assert!(buffer[(column, y)].modifier.contains(Modifier::BOLD));
        }
        assert_ne!(buffer[(end, y)].fg, Color::Red, "the final dot, as before");
    }

    /// The text of each line of a header.
    fn header_texts(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect()
            })
            .collect()
    }

    /// NS-63, D2: in one row, only the title is cut, with `…`; the warning stays whole.
    #[test]
    fn a_title_that_does_not_fit_is_cut_and_the_warning_stays_whole() {
        let name = "proj · Dev · NS-1";
        let title = Some("Título do ticket");
        let lines = header_lines_titled(name, title, true, 40, 1);
        assert_eq!(
            header_texts(&lines),
            ["proj · Dev · NS-1 · Título do… · na jail"]
        );
        let lines = header_lines_titled(name, title, false, 80, 1);
        assert_eq!(
            header_texts(&lines),
            ["proj · Dev · NS-1 · Título d… · FORA DA JAIL: o agente roda direto no seu shell."]
        );
        // The warning keeps its red, the cut title not.
        let red: String = lines[0]
            .spans
            .iter()
            .filter(|span| span.style.fg == Some(Color::Red))
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(red, OFF_JAIL);
        // Control: the whole title where it fits.
        let lines = header_lines_titled(name, title, true, 46, 1);
        assert_eq!(
            header_texts(&lines),
            ["proj · Dev · NS-1 · Título do ticket · na jail"]
        );
    }

    /// NS-63, D2: the last resort is the title `…` alone; below it, the header of before.
    #[test]
    fn a_title_is_only_an_ellipsis_or_left_out_when_nothing_else_fits() {
        let name = "proj · Dev · NS-1";
        let title = Some("Título do ticket");
        let lines = header_lines_titled(name, title, true, 31, 1);
        assert_eq!(header_texts(&lines), ["proj · Dev · NS-1 · … · na jail"]);
        let lines = header_lines_titled(name, title, true, 30, 1);
        assert_eq!(header_texts(&lines), ["proj · Dev · NS-1 · na jail"]);
        assert_eq!(lines, header_lines(name, true, 30), "the header of before");
        // Out of the jail too: the header of before fills its row, the title is left out and the
        // warning is whole.
        let lines = header_lines_titled(name, title, false, 68, 1);
        assert_eq!(lines, header_lines(name, false, 68));
        assert_eq!(
            header_texts(&lines),
            ["proj · Dev · NS-1 · FORA DA JAIL: o agente roda direto no seu shell."]
        );
        assert!(!header_texts(&lines).concat().contains('…'));
        // No title (or an empty one): the header of before.
        assert_eq!(
            header_lines_titled(name, None, false, 100, 1),
            header_lines(name, false, 100)
        );
        assert_eq!(
            header_lines_titled(name, Some(""), true, 100, 1),
            header_lines(name, true, 100)
        );
    }

    /// NS-63, D2: the cut never splits a grapheme (wide or with a combining accent) nor passes
    /// the width; a control character of the title shows as `?`.
    #[test]
    fn the_cut_of_the_title_keeps_whole_graphemes_and_the_width() {
        let name = "proj · Dev · NS-1";
        let lines = header_lines_titled(name, Some("日本語 título"), true, 34, 1);
        assert_eq!(header_texts(&lines), ["proj · Dev · NS-1 · 日… · na jail"]);
        assert!(lines[0].width() <= 34);
        let lines = header_lines_titled(name, Some("e\u{301}xito longo"), true, 32, 1);
        assert_eq!(
            header_texts(&lines),
            ["proj · Dev · NS-1 · e\u{301}… · na jail"]
        );
        assert!(lines[0].width() <= 32);
        let lines = header_lines_titled(name, Some("a\tb"), true, 100, 1);
        assert_eq!(header_texts(&lines), ["proj · Dev · NS-1 · a?b · na jail"]);
    }

    /// NS-63, D2 (decision of the user): in the jail, in a narrow panel, the title takes the rows
    /// the warning out of the jail would take, never one more.
    #[test]
    fn in_the_jail_a_title_takes_the_rows_to_spare_and_no_more() {
        let name = "proj · Dev · NS-1";
        let rows = header_rows(name, Rect::new(0, 0, 58, 22));
        assert_eq!(rows, 2, "the warning out of the jail wraps in 2 rows");
        assert_eq!(header_lines(name, true, 58).len(), 1, "control");
        let title = "Título do ticket que é longo o bastante para não caber numa linha";
        let lines = header_lines_titled(name, Some(title), true, 58, rows);
        assert_eq!(lines.len(), 2);
        let texts = header_texts(&lines);
        assert!(texts.join(" ").contains(title), "{texts:?}");
        assert!(texts[1].ends_with(" · na jail"), "{texts:?}");
        let longer = format!("{title} {title}");
        let lines = header_lines_titled(name, Some(&longer), true, 58, rows);
        assert_eq!(lines.len(), 2, "cut, not one row more");
        let texts = header_texts(&lines);
        assert!(texts[1].ends_with("… · na jail"), "{texts:?}");
    }

    /// NS-63, D1/D2: whatever the title, the header fits in the rows it has without one
    /// (`header_rows`), and the warning is whole wherever it is whole without the title.
    #[test]
    fn the_title_never_takes_a_row_nor_cuts_the_warning() {
        let name = "proj · Dev · NS-1";
        let titles = [
            "x",
            "Título do ticket",
            "Um título bem longo, com muitas palavras, que não cabe em nenhum painel estreito \
             deste mundo",
            "Umapalavraenormesemnenhumespaçoquenãocabeemlinhanenhumadopainel",
        ];
        let (mut cut, mut whole, mut left_out) = (false, false, false);
        let squeeze = |text: &str| text.replace(' ', "");
        for width in [12, 22, 32, 42, 60, 80, 100, 140] {
            for height in [1, 3, 9, 27, 40] {
                let inner = Block::bordered().inner(Rect::new(40, 0, width, height));
                let rows = header_rows(name, inner);
                for jail in [true, false] {
                    let warning = if jail { "na jail" } else { OFF_JAIL };
                    let before = header_lines(name, jail, inner.width);
                    for title in titles {
                        let lines = header_lines_titled(name, Some(title), jail, inner.width, rows);
                        let case = format!("{inner:?} {jail} {title:?}");
                        if before.len() <= usize::from(rows) {
                            assert!(lines.len() <= usize::from(rows), "{case}");
                        } else {
                            assert_eq!(lines, before, "capped: the header of before: {case}");
                        }
                        let text = squeeze(&header_texts(&lines).concat());
                        if squeeze(&header_texts(&before).concat()).contains(&squeeze(warning)) {
                            assert!(text.contains(&squeeze(warning)), "{case}");
                        }
                        if text.contains(&squeeze(title)) {
                            whole = true;
                        } else if text.contains('…') {
                            cut = true;
                        } else {
                            left_out = true;
                        }
                    }
                }
            }
        }
        assert!(
            cut && whole && left_out,
            "controls: {cut} {whole} {left_out}"
        );
    }

    #[test]
    fn the_agent_terminal_takes_the_rest_of_the_screen() {
        // The header takes one row when it fits, and the terminal the rest (in a panel of one
        // row, nothing).
        let name = "proj · PO · NS-1";
        assert_eq!(header_rows(name, Rect::new(0, 0, 100, 30)), 1);
        assert_eq!(header_rows(name, Rect::new(0, 0, 10, 1)), 1);
        // Inside the border (NS-37): 98x28, the header on its first row.
        let mut parser = vt100::Parser::new(27, 98, 0);
        parser.process(b"\x1b[31mlinha um\x1b[0m\r\nlinha dois\x1b[27;1Hfim");
        let buffer = render_agent("proj · PO · NS-1", None, true, Some(parser.screen()));
        assert!(inside_row(&buffer, 2).starts_with("linha um"));
        assert!(inside_row(&buffer, 3).starts_with("linha dois"));
        assert_eq!(
            buffer[(1, 2)].fg,
            Color::Indexed(1),
            "the colors of the program"
        );
        // No status line nor help: the last row of the program is the last one inside the
        // border, above its bottom.
        assert_eq!(find(&buffer, "fim"), Some((28, 1)), "{}", text(&buffer));
        assert_eq!(buffer[(0, 29)].symbol(), "┗");
    }

    fn precheck(jail: bool) -> Precheck {
        Precheck {
            jail,
            jira: false,
            sentry: false,
            jira_url: None,
            warning: None,
        }
    }

    #[test]
    fn the_menu_lists_the_types_with_the_selection() {
        let mut f = fixture();
        let t = ticket(1, "NS-1", "Corrigir o login", false, false);
        let types = StageType::menu(true, false);
        f.app.dialog = Some(Dialog::ChooseRole {
            project: "/x".into(),
            holder: (&t).into(),
            precheck: precheck(false),
            types: types.clone(),
            index: 1,
        });
        let buffer = render(&f.app);
        assert_has(&buffer, " Abrir agente ");
        assert_has(&buffer, "Ticket NS-1 — Corrigir o login");
        assert_has(&buffer, "Qual papel você quer acionar?");
        let rows = ["PO", "> Tech Leader", "Desenvolvimento", "Review"]
            .map(|label| find(&buffer, label).unwrap().0);
        assert!(rows.windows(2).all(|w| w[0] < w[1]));
        let (y, x) = find(&buffer, "> Tech Leader").unwrap();
        assert!(buffer[(x + 2, y)].modifier.contains(Modifier::REVERSED));
        assert_eq!(
            last_line(&buffer).trim(),
            "↑/↓ escolher · Enter confirmar · Esc cancelar"
        );
        assert_has(&render_at(&f.app, 40, 30, None), "Review");
        for (back, verb) in [(Some(0), "voltar"), (None, "cancelar")] {
            let choices = stages::types_of_role(&types, crate::agents::Stage::Po);
            f.app.dialog = Some(Dialog::ChooseType {
                project: "/x".into(),
                holder: (&t).into(),
                precheck: precheck(false),
                types: choices.clone(),
                index: 1,
                back,
            });
            let buffer = render(&f.app);
            assert_has(&buffer, "Papel: PO");
            assert_has(&buffer, "Qual tipo de conversa você quer iniciar?");
            let rows: Vec<_> = choices
                .iter()
                .map(|kind| find(&buffer, kind.short_label()).unwrap().0)
                .collect();
            assert!(rows.windows(2).all(|w| w[0] < w[1]));
            for absent in ["PO - ", "Tech Leader - ", "Sentry"] {
                assert!(find(&buffer, absent).is_none());
            }
            assert_eq!(
                last_line(&buffer).trim(),
                format!("↑/↓ escolher · Enter abrir · Esc {verb}")
            );
            assert_has(
                &render_at(&f.app, 40, 30, None),
                "Criar ticket a partir do Jira",
            );
        }
    }

    // ---- NS-70: the step Motor ----

    /// The step Motor of the ticket NS-1 and the type Dev, `index` selected.
    fn engine_step(index: usize, codex_dir: bool, sibling: bool) -> Dialog {
        let t = ticket(1, "NS-1", "Corrigir o login", false, false);
        Dialog::ChooseEngine {
            engines: Engine::ALL.to_vec(),
            suggestion: None,
            project: PathBuf::from("/x/meu-proj"),
            holder: (&t).into(),
            precheck: precheck(false),
            kind: StageType::Development,
            index,
            codex_dir,
            sibling,
        }
    }

    /// The step shows the type and the two engines, the selected one marked; the warning of an
    /// agent of the same stage with any engine selected, the one of the `.codex/` folder only
    /// with Codex selected; a common dialog, with the keys of the session, in 40 columns.
    #[test]
    fn the_step_motor_shows_the_engines_and_its_warnings() {
        let sibling = "já existe um agente desta etapa neste ticket";
        let folder = "este projeto tem uma pasta .codex/";
        for (index, codex_dir, has_sibling, shows) in [
            (0, false, false, vec![]),
            (0, true, false, vec![]),
            (1, true, false, vec![folder]),
            (0, true, true, vec![sibling]),
            (1, true, true, vec![sibling, folder]),
            (1, false, true, vec![sibling]),
        ] {
            let dialog = engine_step(index, codex_dir, has_sibling);
            assert!(!dialog.irreversible() && !dialog.touches_jail() && !dialog.takes_text());
            let mut f = fixture();
            f.app.dialog = Some(dialog);
            let buffer = render_at(&f.app, 140, 30, None);
            let screen = flat(&buffer);
            assert_has(&buffer, "Abrir agente");
            assert_has(&buffer, "Tipo: Desenvolvimento");
            assert_has(&buffer, "Qual motor vai rodar o agente?");
            let (selected, other) = if index == 0 {
                ("Claude", "Codex")
            } else {
                ("Codex", "Claude")
            };
            assert_has(&buffer, &format!("> {selected}"));
            assert_has(&buffer, &format!("  {other}"));
            for warning in [sibling, folder] {
                assert_eq!(
                    screen.contains(warning),
                    shows.contains(&warning),
                    "{index} {codex_dir} {has_sibling}: {warning}: {screen}"
                );
            }
            assert!(screen.contains("↑/↓ escolher · Enter confirmar · Esc cancelar"));
            // In 40 columns: the engines whole, the warnings wrapped.
            let buffer = render_at(&f.app, 40, 30, None);
            assert_has(&buffer, &format!("> {selected}"));
            if has_sibling {
                assert!(
                    flat(&buffer).contains("conversa do anterior"),
                    "{}",
                    text(&buffer)
                );
            }
        }
        // Of an epic: its noun.
        assert_eq!(
            sibling_warning(&Holder {
                owner: Owner::Epic(1),
                ..engine_step_holder()
            }),
            "Aviso: já existe um agente desta etapa neste épico. O novo começa dos arquivos do \
             épico (o plano e o review), sem a conversa do anterior."
        );
    }

    #[test]
    fn the_engine_step_displays_and_wraps_the_suggestion() {
        use crate::complexity::{Assessment, suggest};

        let mut f = fixture();
        for (assessment, index, codex, expected, label) in [
            (
                Assessment::Scored {
                    score: 4,
                    justification: "3 arquivos, migração aditiva, com testes".into(),
                },
                1,
                true,
                "Sugestão: Codex, nota 4 — 3 arquivos, migração aditiva, com testes",
                "> Codex (sugerido)",
            ),
            (
                Assessment::Scored {
                    score: 4,
                    justification: "3 arquivos, migração aditiva, com testes".into(),
                },
                0,
                false,
                "Sugestão: Codex, nota 4 — 3 arquivos, migração aditiva, com testes",
                "  Codex (sugerido)",
            ),
            (
                Assessment::Missing,
                0,
                true,
                "Sugestão: Claude — sem bloco de complexidade",
                "> Claude (sugerido)",
            ),
            (
                Assessment::Invalid,
                0,
                true,
                "Sugestão: Claude — bloco inválido",
                "> Claude (sugerido)",
            ),
            (
                Assessment::NoPlan,
                0,
                true,
                "Sugestão: Claude — plano não encontrado",
                "> Claude (sugerido)",
            ),
        ] {
            let mut dialog = engine_step(index, false, false);
            if let Dialog::ChooseEngine { suggestion, .. } = &mut dialog {
                *suggestion = Some(suggest(assessment));
            }
            f.app.deps.codex = codex;
            f.app.dialog = Some(dialog);
            let wide = render_at(&f.app, 140, 30, None);
            assert_has(&wide, expected);
            assert_has(&wide, "Lida de .nick/docs/NS-1/plan.md. A decisão é sua.");
            assert_has(&wide, label);
            let narrow = render_at(&f.app, 40, 30, None);
            assert_has(&narrow, label);
            assert_has(&narrow, "Lida de .nick/docs/NS-1/plan.md.");
            if expected.contains("nota 4") {
                assert!(flat(&narrow).contains("migração aditiva, com testes"));
            }
            assert_eq!(flat(&narrow).contains("O codex não está no PATH."), !codex);
        }
    }

    #[test]
    fn unavailable_targets_explain_the_fallback_on_the_engine_step() {
        for (target, other) in [
            (Engine::Claude, Engine::Codex),
            (Engine::Codex, Engine::Claude),
        ] {
            for disabled in [true, false] {
                let mut f = fixture();
                let mut dialog = engine_step(0, true, false);
                let Dialog::ChooseEngine {
                    engines,
                    suggestion,
                    ..
                } = &mut dialog
                else {
                    unreachable!()
                };
                *engines = vec![other];
                *suggestion = Some(crate::suggestion::for_review(Some(other), target));
                let message = if disabled {
                    f.app.engines.chosen = Some(vec![other]);
                    format!("O {} está desativado nas Configurações.", target.label())
                } else {
                    f.app.deps.claude = target != Engine::Claude;
                    f.app.deps.codex = target != Engine::Codex;
                    format!("O {} não está no PATH.", target.key())
                };
                f.app.dialog = Some(dialog);
                let screen = flat(&render_at(&f.app, 40, 30, None));
                assert!(screen.contains(&message), "{screen}");
                assert!(screen.contains(&format!("> {}", other.label())));
                assert_eq!(screen.contains("pasta .codex/"), other == Engine::Codex);
            }
        }
    }

    #[test]
    fn the_review_engine_step_explains_and_wraps_the_suggestion() {
        use crate::suggestion::for_review;

        let mut f = fixture();
        for (last, codex, index, expected, label) in [
            (
                Some(Engine::Claude),
                true,
                1,
                "Sugestão: Codex — oposto do Dev: Claude",
                "> Codex (sugerido)",
            ),
            (
                Some(Engine::Codex),
                true,
                0,
                "Sugestão: Claude — oposto do Dev: Codex",
                "> Claude (sugerido)",
            ),
            (
                None,
                true,
                0,
                "Sugestão: Claude — sem agente de Dev no ticket",
                "> Claude (sugerido)",
            ),
            (
                Some(Engine::Claude),
                false,
                0,
                "Sugestão: Codex — oposto do Dev: Claude",
                "  Codex (sugerido)",
            ),
        ] {
            let mut dialog = engine_step(index, false, false);
            if let Dialog::ChooseEngine {
                kind, suggestion, ..
            } = &mut dialog
            {
                *kind = StageType::Review;
                *suggestion = Some(for_review(last, Engine::Claude));
            }
            f.app.deps.codex = codex;
            f.app.dialog = Some(dialog);

            let wide = render_at(&f.app, 140, 30, None);
            assert_has(&wide, expected);
            assert_has(&wide, "A decisão é sua.");
            assert!(!flat(&wide).contains("Lida de"));
            assert_has(&wide, label);

            let narrow = render_at(&f.app, 40, 30, None);
            assert_has(&narrow, label);
            assert!(flat(&narrow).contains(expected));
            assert!(!text(&narrow).contains(expected));
            assert_eq!(flat(&narrow).contains("O codex não está no PATH."), !codex);
            if !codex {
                assert_has(&narrow, "> Claude");
                assert!(!flat(&narrow).contains("> Codex (sugerido)"));
            }
        }
    }

    fn engine_step_holder() -> Holder {
        (&ticket(1, "NS-1", "Corrigir o login", false, false)).into()
    }

    /// The session after the step Motor names the engine chosen.
    #[test]
    fn the_choice_of_the_session_names_the_engine() {
        for (engine, label) in [
            (crate::agents::Engine::Claude, "Motor: Claude"),
            (crate::agents::Engine::Codex, "Motor: Codex"),
        ] {
            let t = ticket(1, "NS-1", "Corrigir o login", false, false);
            let mut f = fixture();
            f.app.dialog = Some(Dialog::ChooseSession {
                suggestion: None,
                project: PathBuf::from("/x/meu-proj"),
                holder: (&t).into(),
                precheck: precheck(false),
                kind: StageType::Development,
                engine,
                index: 0,
            });
            assert_has(&render_at(&f.app, 140, 30, None), label);
        }
    }

    // ---- NS-62: link a session of claude opened out of the nick ----

    const LINKED: &str = "1b4e28ba-2fa1-4d3b-a3f5-ef1d2c3b4a5e";

    /// The three dialogs of the link, of the ticket NS-1 and the type Dev.
    fn link_dialogs(index: usize, input: &str, session: &str, age: u64) -> [Dialog; 3] {
        let t = ticket(1, "NS-1", "Corrigir o login", false, false);
        let holder: Holder = (&t).into();
        let project = PathBuf::from("/x/meu-proj");
        let kind = StageType::Development;
        [
            Dialog::ChooseSession {
                suggestion: None,
                project: project.clone(),
                holder: holder.clone(),
                precheck: precheck(false),
                kind,
                engine: crate::agents::Engine::Claude,
                index,
            },
            Dialog::LinkSession {
                engine: crate::agents::Engine::Claude,
                suggestion: None,
                project: project.clone(),
                holder: holder.clone(),
                precheck: precheck(false),
                kind,
                input: input.into(),
            },
            Dialog::ConfirmLinkInUse {
                engine: crate::agents::Engine::Claude,
                suggestion: None,
                project,
                holder,
                precheck: precheck(false),
                kind,
                session: session.into(),
                latest: session.into(),
                age,
            },
        ]
    }

    #[test]
    fn the_choice_of_the_session_shows_the_type_and_the_selection() {
        for (index, selected, other) in [
            (0, "> Sessão nova", "  Vincular sessão existente"),
            (1, "> Vincular sessão existente", "  Sessão nova"),
        ] {
            let mut f = fixture();
            let [choose, _, _] = link_dialogs(index, "", LINKED, 0);
            f.app.dialog = Some(choose);
            let buffer = render(&f.app);
            assert_has(&buffer, " Abrir agente ");
            assert_has(&buffer, "Ticket NS-1 — Corrigir o login");
            assert_has(&buffer, "Tipo: Desenvolvimento");
            let (y, x) = find(&buffer, selected).unwrap();
            assert!(buffer[(x + 2, y)].modifier.contains(Modifier::REVERSED));
            let (oy, ox) = find(&buffer, other).unwrap();
            assert!(!buffer[(ox + 2, oy)].modifier.contains(Modifier::REVERSED));
            let (new, _) = find(&buffer, "Sessão nova").unwrap();
            let (link, _) = find(&buffer, "Vincular sessão existente").unwrap();
            assert_eq!(link, new + 1, "the new one first, one row each");
            assert_eq!(
                last_line(&buffer).trim(),
                "↑/↓ escolher · Enter confirmar · Esc cancelar"
            );
        }
    }

    #[test]
    fn the_field_of_the_link_shows_the_label_the_help_and_the_cursor() {
        let mut f = fixture();
        let [_, field, _] = link_dialogs(0, "1b4e\x1b[2J", LINKED, 0);
        f.app.dialog = Some(field);
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|frame| draw(frame, &f.app)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        assert_has(&buffer, " Abrir agente ");
        assert_has(&buffer, "Ticket NS-1 — Corrigir o login");
        let (label, _) = find(&buffer, "ID da sessão do claude:").unwrap();
        let (y, x) = find(&buffer, "1b4e?[2J").expect("the text by printable");
        assert_eq!(y, label + 1);
        terminal.backend_mut().assert_cursor_position((x + 8, y));
        let (help, _) = find(&buffer, "O ID aparece no /status do claude.").unwrap();
        assert!(help > y, "the help below the field");
        assert_eq!(last_line(&buffer).trim(), "Enter vincular · Esc cancelar");
        // A long text keeps its end and the cursor in the box (the one-line field of before).
        let long = format!("{}fim", "x".repeat(200));
        let [_, field, _] = link_dialogs(0, &long, LINKED, 0);
        f.app.dialog = Some(field);
        terminal.draw(|frame| draw(frame, &f.app)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let (label_y, label_x) = find(&buffer, "ID da sessão do claude:").unwrap();
        let line = text(&buffer)
            .lines()
            .nth(usize::from(label_y) + 1)
            .unwrap()
            .to_string();
        let inside: String = line.chars().skip(usize::from(label_x)).collect();
        let inside = inside.split('┃').next().unwrap().trim_end().to_string();
        assert!(
            inside.starts_with('…') && inside.ends_with("fim"),
            "{inside:?}"
        );
        let width = u16::try_from(inside.chars().count()).unwrap();
        terminal
            .backend_mut()
            .assert_cursor_position((label_x + width, label_y + 1));
    }

    #[test]
    fn the_warning_of_a_recent_conversation_says_what_may_happen() {
        let mut f = fixture();
        let [_, _, confirm] = link_dialogs(0, "", "1b4e\x1b[2J", 37);
        f.app.dialog = Some(confirm);
        let buffer = render(&f.app);
        assert_has(&buffer, " Abrir agente ");
        assert_has(&buffer, "Ticket NS-1 — Corrigir o login");
        assert!(
            flat(&buffer).contains(
                "A conversa 1b4e?[2J mudou há 37 s. Ela pode estar aberta num claude fora do \
                 nick, e dois claude na mesma sessão podem estragar a conversa. Abrir mesmo \
                 assim? (s/N)"
            ),
            "{}",
            flat(&buffer)
        );
        assert_eq!(
            last_line(&buffer).trim(),
            "s abrir · qualquer outra tecla cancela"
        );
    }

    #[test]
    fn codex_link_dialogs_show_the_program_at_forty_columns() {
        let mut f = fixture();
        let [_, mut field, mut warning] = link_dialogs(0, "", LINKED, 37);
        let Dialog::LinkSession { engine, .. } = &mut field else {
            unreachable!()
        };
        *engine = crate::agents::Engine::Codex;
        let Dialog::ConfirmLinkInUse { engine, .. } = &mut warning else {
            unreachable!()
        };
        *engine = crate::agents::Engine::Codex;
        f.app.dialog = Some(field);
        let buffer = render_at(&f.app, 40, 30, None);
        assert_has(&buffer, "ID da sessão do codex:");
        assert!(flat(&buffer).contains("codex resume <id>"));
        f.app.dialog = Some(warning);
        let buffer = render_at(&f.app, 40, 30, None);
        assert!(flat(&buffer).contains("num codex fora do nick"));
    }

    /// The three dialogs are common ones (cyan): none is irreversible nor touches the jail, and
    /// they fit a narrow terminal, with their keys on the help.
    #[test]
    fn the_dialogs_of_the_link_are_common_and_fit_a_narrow_terminal() {
        for dialog in link_dialogs(1, LINKED, LINKED, 5) {
            let name = variant(&dialog);
            assert!(!dialog.irreversible(), "{name}");
            assert!(!dialog.touches_jail(), "{name}");
            assert_eq!(dialog.takes_text(), name == "LinkSession", "{name}");
            let keys = dialog_keys(&dialog);
            let longest = one_of_each_dialog()
                .iter()
                .filter(|d| {
                    !matches!(
                        variant(d).as_str(),
                        "ChooseSession" | "LinkSession" | "ConfirmLinkInUse"
                    )
                })
                .map(|d| dialog_keys(d).chars().count())
                .max()
                .unwrap();
            assert!(
                keys.chars().count() <= longest,
                "{name}: no longer than the keys of the dialogs of before"
            );
            let mut f = fixture();
            f.app.dialog = Some(dialog);
            let buffer = render_at(&f.app, 40, 20, None);
            assert_has(&buffer, "Abrir agente");
            let (y, x) = find(&buffer, "┏").expect(&name);
            assert_border_color(&buffer, (x, y), "┏", Some(FOCUS_COLOR));
            assert!(flat(&buffer).contains(keys), "{name}: {}", flat(&buffer));
        }
    }

    /// The form of `kind` with `values`, `focus` on the field.
    fn form(kind: StageType, values: &[&str], focus: usize) -> Fixture {
        let mut f = fixture();
        let t = ticket(1, "NS-1", "Corrigir o login", false, false);
        f.app.dialog = Some(Dialog::StageForm {
            variant: Default::default(),
            suggestion: None,
            project: PathBuf::from("/x/meu-proj"),
            holder: (&t).into(),
            precheck: precheck(false),
            kind,
            engine: crate::agents::Engine::Claude,
            values: values.iter().map(|v| v.to_string()).collect(),
            focus,
            plan_missing: false,
        });
        f
    }

    #[test]
    fn epic_plan_form_fits_in_80_by_24() {
        let f = form(StageType::PoEpicPlan, &["EPIC-1", "", "fonte.md"], 2);
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|frame| draw(frame, &f.app)).unwrap();
        let buffer = terminal.backend().buffer();
        for field in StageType::PoEpicPlan.fields() {
            assert!(flat(buffer).contains(field.label), "{}", flat(buffer));
        }
        let (y, x) = find(buffer, "fonte.md").unwrap();
        terminal.backend_mut().assert_cursor_position((x + 8, y));
    }

    #[test]
    fn the_form_shows_each_question_with_the_editor_field_empty_or_filled() {
        let f = form(StageType::TechLeader, &["NS-1", "Título x", ""], 1);
        let buffer = render(&f.app);
        assert_has(&buffer, "Tipo: Tech Leader - Criar plano");
        let (id, _) = find(&buffer, "ID do Jira (ex: SC-123):").unwrap();
        let (title, _) = find(&buffer, "Título da tarefa:").unwrap();
        let (description, _) = find(&buffer, "Descrição / contexto:").unwrap();
        assert!(id < title && title < description);
        let (_, x) = find(&buffer, "Título da tarefa:").unwrap();
        assert!(
            buffer[(x, title)].modifier.contains(Modifier::BOLD),
            "focused"
        );
        assert_has(&buffer, "(vazio — Enter abre o editor)");
        let f = form(
            StageType::TechLeader,
            &["NS-1", "Título x", "Primeira linha\nsegunda\nterceira"],
            2,
        );
        let buffer = render(&f.app);
        assert_has(&buffer, "Primeira linha (3 linhas; Enter edita)");
        assert!(find(&buffer, "segunda").is_none(), "only the first line");
        let f = form(StageType::Po, &["", "uma"], 1);
        assert_has(&render(&f.app), "uma (1 linha; Enter edita)");
        assert!(
            last_line(&render(&f.app)).contains("Tab/↑/↓ trocar de campo"),
            "{}",
            last_line(&render(&f.app))
        );
    }

    #[test]
    fn the_label_of_the_plan_shows_the_current_id() {
        let f = form(StageType::Development, &["SC-42", ""], 0);
        let buffer = render(&f.app);
        assert_has(&buffer, "Arquivo do plano (opcional, Enter para usar");
        assert!(
            flat(&buffer).contains(".nick/docs/SC-42/plan.md):"),
            "{}",
            flat(&buffer)
        );
    }

    /// The preview of a prompt of `rows` lines, scrolled `scroll` down.
    fn preview(rows: usize, scroll: usize, jail: bool, warning: Option<&str>) -> Fixture {
        let mut f = fixture();
        let t = ticket(1, "NS-1", "Corrigir o login", false, false);
        f.app.dialog = Some(Dialog::ConfirmPrompt {
            variant: Default::default(),
            suggestion: None,
            project: PathBuf::from("/x/meu-proj"),
            holder: (&t).into(),
            precheck: precheck(jail),
            kind: StageType::PoDiscussion,
            engine: crate::agents::Engine::Claude,
            rendered: Rendered {
                log: PathBuf::from("/estado/logs/proj-1/po_discussion_20261119_120000.md"),
                prompt: (1..=rows).map(|i| format!("linha {i}\n")).collect(),
                status: if jail {
                    "⚠️ Jail (ai-jail): ativa | modo de clipboard médio".into()
                } else {
                    "Jail (ai-jail): desligada — o agente roda direto no seu shell.".into()
                },
                warning: warning.map(str::to_string),
            },
            scroll,
        });
        f
    }

    /// NS-70: the question of the preview names the program of the engine chosen (`codex` for a
    /// Codex agent; `claude` as before).
    #[test]
    fn the_question_of_the_preview_names_the_engine() {
        let mut f = preview(5, 0, false, None);
        if let Some(Dialog::ConfirmPrompt { engine, .. }) = f.app.dialog.as_mut() {
            *engine = crate::agents::Engine::Codex;
        }
        let buffer = render(&f.app);
        assert_has(&buffer, "Confirma o envio para o codex? (s/N)");
        assert!(!flat(&buffer).contains("para o claude"));
    }

    #[test]
    fn the_preview_shows_the_status_the_prompt_and_the_question() {
        let f = preview(
            5,
            0,
            false,
            Some("Aviso: plano antigo em docs/plans/NS-1_x.md"),
        );
        let buffer = render(&f.app);
        assert_has(&buffer, " Prompt final ");
        let (row, x) = find(&buffer, "FORA DA JAIL: o agente roda direto no seu shell.").unwrap();
        let cell = &buffer[(x, row)];
        assert_eq!(cell.fg, Color::Red);
        assert!(cell.modifier.contains(Modifier::BOLD));
        assert_has(
            &buffer,
            "Jail (ai-jail): desligada — o agente roda direto no seu shell.",
        );
        assert_has(&buffer, "Aviso: plano antigo em docs/plans/NS-1_x.md");
        for i in 1..=5 {
            assert_has(&buffer, &format!("linha {i}"));
        }
        assert_has(&buffer, "linhas 1–5 de 5");
        assert_has(&buffer, "Confirma o envio para o claude? (s/N)");
        assert_has(
            &buffer,
            "Salvo em /estado/logs/proj-1/po_discussion_20261119_120000.md",
        );
        assert_has(&buffer, PROMPT_KEYS);
        // In the jail: no warning in red.
        let buffer = render(&preview(5, 0, true, None).app);
        assert!(find(&buffer, "FORA DA JAIL").is_none());
        assert_has(&buffer, "Jail (ai-jail): ativa | modo de clipboard médio");
    }

    #[test]
    fn the_preview_scrolls_and_says_where_it_is() {
        let area = Rect::new(0, 0, 100, 30);
        let (rows, max) = prompt_window(&preview(100, 0, true, None).app, area).unwrap();
        assert_eq!(max, 100 - rows);
        assert_eq!(
            prompt_window(&fixture().app, area),
            None,
            "no preview, no window"
        );
        let buffer = render(&preview(100, 10, true, None).app);
        assert_has(&buffer, &format!("linhas 11–{} de 100", 10 + rows));
        assert!(find(&buffer, "linha 10 ").is_none() && find(&buffer, "linha 10\n").is_none());
        assert_has(&buffer, "linha 11");
        assert!(find(&buffer, &format!("linha {}", 11 + rows)).is_none());
        // A scroll past the end is drawn at the end.
        let buffer = render(&preview(100, 500, true, None).app);
        assert_has(&buffer, "linha 100");
        assert_has(&buffer, &format!("linhas {}–100 de 100", 101 - rows));
    }

    #[test]
    fn a_long_line_of_the_prompt_wraps_keeping_its_indentation() {
        assert_eq!(
            wrap_keeping_spaces("  um dois tres", 8),
            ["  um ", "dois ", "tres"]
        );
        assert_eq!(wrap_keeping_spaces("", 8), [""]);
        assert_eq!(wrap_keeping_spaces("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        // Wide characters count 2 columns; one wider than the row still goes, alone.
        assert_eq!(wrap_keeping_spaces("日本語", 4), ["日本", "語"]);
        assert_eq!(wrap_keeping_spaces("日x", 1), ["日", "x"]);
        // A long line (the limit of an argument is 128 KiB) wraps in linear time.
        let long = "palavra ".repeat(16 * 1024);
        let start = std::time::Instant::now();
        let rows = wrap_keeping_spaces(&long, 80);
        assert_eq!(rows.concat(), long);
        assert!(
            start.elapsed() < std::time::Duration::from_millis(500),
            "{:?}",
            start.elapsed()
        );
    }

    #[test]
    fn a_tab_of_the_prompt_shows_as_spaces_up_to_the_next_stop() {
        assert_eq!(expand_tabs("a\tb"), "a       b");
        assert_eq!(expand_tabs("\tx"), "        x");
        assert_eq!(expand_tabs("abcdefgh\ti"), "abcdefgh        i");
        assert_eq!(expand_tabs("sem tab"), "sem tab");
        let mut f = preview(1, 0, true, None);
        if let Some(Dialog::ConfirmPrompt { rendered, .. }) = &mut f.app.dialog {
            rendered.prompt = "fn main() {\n\tcodigo();\n}\n".into();
        }
        let buffer = render(&f.app);
        assert_has(&buffer, "        codigo();");
        assert!(find(&buffer, "?codigo").is_none(), "no ? for the tab");
    }

    #[test]
    fn the_preview_covers_the_screen_above_the_help_and_the_keys_show_once() {
        let f = preview(100, 0, true, None);
        let buffer = render(&f.app);
        let text = text(&buffer);
        assert_eq!(text.matches(PROMPT_KEYS).count(), 1, "{text}");
        assert_eq!(
            last_line(&buffer).trim(),
            PROMPT_KEYS,
            "the keys on the help line"
        );
        // Nothing of the list behind shows through: no corner of its frame beside the box.
        for (row, line) in text.lines().enumerate().take(29) {
            assert!(
                !line.starts_with('└') && !line.starts_with('┌'),
                "{row}: {line}"
            );
        }
    }

    #[test]
    fn the_preview_on_a_narrow_terminal_does_not_panic() {
        for (w, h) in [(20, 10), (8, 4), (3, 3), (1, 1)] {
            render_at(&preview(30, 3, false, Some("Aviso")).app, w, h, None);
        }
        render_at(
            &form(StageType::Development, &["SC-1", ""], 1).app,
            20,
            8,
            None,
        );
    }

    #[test]
    fn the_agent_alert_shows_each_line_of_the_message() {
        let mut f = fixture();
        f.app.dialog = Some(Dialog::AgentError {
            message: "Nada foi aberto.\n\nErro: a jail não funciona.\nDetalhe \x1b[2J".into(),
        });
        let buffer = render(&f.app);
        assert_has(&buffer, " Agente não aberto ");
        assert_has(&buffer, "Erro: a jail não funciona.");
        assert_has(&buffer, "Detalhe ?[2J");
        let (a, _) = find(&buffer, "Nada foi aberto.").unwrap();
        let (b, _) = find(&buffer, "Erro: a jail").unwrap();
        let (c, _) = find(&buffer, "Detalhe").unwrap();
        assert_eq!(
            (b, c),
            (a + 2, a + 3),
            "one row per line, the blank one included"
        );
        assert_eq!(last_line(&buffer).trim(), "Enter/Esc fechar");
    }

    // ---- several agents side by side (NS-34) ----

    use crate::keys::Shortcut;
    use crate::launch::{AgentLauncher, RenderRequest};
    use std::path::Path;

    /// Spawns nothing (the jail comes in the precheck given to `open_agent`).
    #[derive(Default)]
    struct NoSpawn {
        panel: Option<Rect>,
        born: Option<Rect>,
    }

    impl AgentLauncher for NoSpawn {
        fn check(&mut self, _: &Path) -> Result<Precheck, String> {
            unreachable!("open_agent does not check again")
        }

        fn render(&mut self, _: &Path, _: &RenderRequest) -> Result<Rendered, String> {
            unreachable!("open_agent does not render")
        }

        fn has_conversation(
            &mut self,
            _: &Path,
            _: &str,
            _: crate::agents::Engine,
        ) -> Result<Option<String>, String> {
            unreachable!("open_agent does not check the conversation")
        }

        fn link_check(
            &mut self,
            _: &Path,
            _: &str,
            _: crate::agents::Engine,
        ) -> Result<crate::launch::LinkCheck, String> {
            unreachable!("open_agent does not check a link")
        }

        fn codex_session(
            &mut self,
            _: &Path,
            _: &str,
        ) -> Result<crate::launch::CodexLookup, String> {
            unreachable!("the UI fixture does not launch Codex")
        }

        fn spawn(
            &mut self,
            _: &Path,
            _: i64,
            _: &str,
            name: &str,
            label: Option<&str>,
            launch: crate::launch::Launch,
        ) -> Result<Vec<String>, crate::launch::SpawnError> {
            self.born = self
                .panel
                .map(|panel| spawn_terminal(panel, name, label, launch.variant()));
            Ok(vec![])
        }
    }

    /// The app with real agents (rows and locks) of the projects `names`, out of the jail when
    /// the name starts with `fora`, opened in that order; the last one is shown with the focus
    /// on its terminal.
    fn with_running(names: &[&str]) -> (Fixture, PathBuf) {
        let mut f = fixture();
        let root = std::fs::canonicalize(f._tmp.path()).unwrap();
        f.app = App::new(Db::open(&root.join("nick.db")).unwrap(), None, None)
            .with_agents(root.join("agents"));
        // A second connection to the same database, to store the projects and tickets.
        let db = Db::open(&root.join("nick.db")).unwrap();
        for name in names {
            let dir = root.join(name);
            std::fs::create_dir_all(dir.join(".nick")).unwrap();
            std::fs::write(dir.join(".nick/nick.conf"), "").unwrap();
            let p = db
                .insert_project("auto_scrum", name, dir.to_str().unwrap())
                .unwrap();
            let t = db.insert_ticket(p.id, "NS-1", false, "t", None).unwrap();
            let _ = p;
            f.app.refresh_tree();
            f.app.open_agent(
                &dir,
                &(&t).into(),
                crate::app::Opening::Prompt {
                    variant: &Default::default(),
                    suggestion: None,
                    kind: StageType::Development,
                    engine: crate::agents::Engine::Claude,
                    log: Path::new("/log.md"),
                    checks: None,
                },
                precheck(!name.starts_with("fora")),
                &mut NoSpawn::default(),
            );
        }
        (f, root)
    }

    fn render_at(app: &App, width: u16, height: u16, screen: Option<&vt100::Screen>) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| draw_with_terminal(frame, app, screen))
            .unwrap();
        terminal.backend().buffer().clone()
    }

    #[test]
    fn with_an_agent_the_list_is_on_the_left_and_the_agent_on_the_right() {
        let (f, _) = with_running(&["proj"]);
        let area = Rect::new(0, 0, 100, 30);
        let areas = layout(&f.app, area);
        // The help keeps the rows the longest help needs (review NS-34, P1): three since the
        // NS-54 (the `c` of the epic and the `d` of the filters; two before).
        assert_eq!(areas.list, Rect::new(0, 0, 40, 26));
        // The panel keeps its border (NS-37): the header and the terminal are inside it.
        assert_eq!(areas.panel, Rect::new(40, 0, 60, 26));
        // NS-57, D11: the header of an agent in the jail has the rows of its version out of
        // it (two at 58 columns), the second one blank; one row each before.
        assert_eq!(areas.header, Rect::new(41, 1, 58, 2));
        assert_eq!(areas.terminal, Rect::new(41, 3, 58, 22));
        assert_eq!(areas.status, Rect::new(0, 26, 100, 1));
        assert_eq!(areas.help, Rect::new(0, 27, 100, 3));
        let agent = f.app.shown_agent().unwrap();
        assert_eq!(agent_area(&f.app, area, agent), areas.terminal);
        let mut parser = vt100::Parser::new(22, 58, 0);
        parser.process(b"primeira\x1b[22;1Hultima");
        let buffer = render_at(&f.app, 100, 30, Some(parser.screen()));
        // NS-63: with the title of the ticket (`t`) between the key and the warning.
        assert_eq!(
            find(&buffer, "proj · Dev · NS-1 · t · na jail"),
            Some((1, 41))
        );
        assert_eq!(find(&buffer, "primeira"), Some((3, 41)));
        assert_eq!(
            find(&buffer, "ultima"),
            Some((24, 41)),
            "the last row of the program"
        );
        let (y, _) = find(&buffer, " Navegação ").unwrap();
        assert_eq!(y, 0);
        assert!(text(&buffer).lines().nth(25).unwrap().starts_with('└'));
        let lines: Vec<String> = text(&buffer).lines().map(str::to_string).collect();
        assert_eq!(
            lines[27].trim(),
            "Ctrl+\\ voltar à lista · Alt+Enter nova linha · Shift+clique: copiar/colar",
            "in the first row"
        );
    }

    #[test]
    fn the_list_takes_at_most_half_of_a_narrow_window() {
        let (f, _) = with_running(&["proj"]);
        let areas = layout(&f.app, Rect::new(0, 0, 60, 30));
        assert_eq!(areas.list.width, 30);
        assert_eq!((areas.panel.x, areas.panel.width), (30, 30));
        for (width, height) in [(20, 10), (3, 3), (1, 1), (100, 4)] {
            let area = Rect::new(0, 0, width, height);
            let areas = layout(&f.app, area);
            let terminal = agent_area(&f.app, area, f.app.shown_agent().unwrap());
            assert_eq!(terminal, areas.terminal, "{width}x{height}");
            let (rows, cols) = crate::agent_session::screen_size(terminal.height, terminal.width);
            assert!(rows >= 2 && cols >= 2, "{width}x{height}");
            let parser = vt100::Parser::new(rows, cols, 0);
            render_at(&f.app, width, height, Some(parser.screen()));
        }
    }

    #[test]
    fn the_warning_out_of_the_jail_wraps_in_the_header_and_the_terminal_shrinks() {
        let (f, _) = with_running(&["proj", "fora"]);
        let area = Rect::new(0, 0, 100, 30);
        let areas = layout(&f.app, area);
        // Inside the border (NS-37) the header wraps at 58 columns.
        assert_eq!(
            areas.header,
            Rect::new(41, 1, 58, 2),
            "decision of the user"
        );
        // One row less since the NS-54 (the help keeps three rows at 100 columns).
        assert_eq!(areas.terminal, Rect::new(41, 3, 58, 22));
        // NS-57, D11: the one in the jail has the same size (its header keeps the rows of the
        // warning, blank); it had one row more before.
        let in_jail = &f.app.agents()[0];
        assert_eq!(agent_area(&f.app, area, in_jail), Rect::new(41, 3, 58, 22));
        let buffer = render_at(&f.app, 100, 30, None);
        let header: Vec<String> = text(&buffer)
            .lines()
            .skip(1)
            .take(2)
            .map(|l| {
                l.chars()
                    .skip(41)
                    .take(58)
                    .collect::<String>()
                    .trim()
                    .to_string()
            })
            .collect();
        // NS-63: with the title of the ticket (`t`) between the key and the warning.
        assert_eq!(
            header.join(" "),
            "fora · Dev · NS-1 · t · FORA DA JAIL: o agente roda direto no seu shell."
        );
        for word in ["FORA DA JAIL", "shell"] {
            let (y, x) = find(&buffer, word).unwrap();
            assert_eq!(buffer[(x, y)].fg, Color::Red, "{word}");
            assert!(buffer[(x, y)].modifier.contains(Modifier::BOLD));
        }
        let (y, x) = find(&buffer, "fora · Dev").unwrap();
        assert_ne!(buffer[(x, y)].fg, Color::Red, "the name is not red");
        let end = find(&buffer, "shell.").unwrap();
        assert_ne!(
            buffer[(end.1 + 5, end.0)].fg,
            Color::Red,
            "nor the final dot"
        );
    }

    #[test]
    fn a_long_status_takes_rows_from_the_panel_too() {
        let (mut f, _) = with_running(&["proj"]);
        f.app.focus = Focus::List;
        f.app.status = Some("palavra ".repeat(30));
        let area = Rect::new(0, 0, 100, 30);
        let areas = layout(&f.app, area);
        assert_eq!(areas.status.height, 3);
        // 2 rows of the border (NS-37), 2 of the header (NS-57, D11: the rows of the warning out
        // of the jail, in the jail too; 1 before) and 3 of the status.
        assert_eq!(areas.terminal.height, 30 - 2 - 2 - 3 - areas.help.height);
        let agent = f.app.shown_agent().unwrap();
        assert_eq!(agent_area(&f.app, area, agent), areas.terminal);
        let buffer = render_at(&f.app, 100, 30, None);
        let lines: Vec<String> = text(&buffer).lines().map(str::to_string).collect();
        let help_rows = usize::from(areas.help.height);
        assert!(
            lines[30 - help_rows - 1].starts_with("palavra"),
            "{lines:?}"
        );
    }

    /// NS-44: the message of the dropped Ctrl+Z fits the one row the status always takes, so
    /// it resizes no PTY (a second row would, NS-34).
    #[test]
    fn the_ctrl_z_message_fits_one_row_and_keeps_the_panel_size() {
        let (mut f, _) = with_running(&["proj"]);
        assert_eq!(f.app.focus, Focus::Terminal);
        let message = "O Ctrl+Z não tem efeito dentro do nick.";
        for width in [100, 60] {
            let area = Rect::new(0, 0, width, 30);
            f.app.status = None;
            let without = layout(&f.app, area);
            f.app.status = Some(message.into());
            let with = layout(&f.app, area);
            assert_eq!(without.status.height, 1, "{width}");
            assert_eq!(with.status.height, 1, "{width}");
            assert_eq!(with.terminal, without.terminal, "{width}");
            let agent = f.app.shown_agent().unwrap();
            assert_eq!(agent_area(&f.app, area, agent), with.terminal, "{width}");
            let buffer = render_at(&f.app, width, 30, None);
            let lines: Vec<String> = text(&buffer).lines().map(str::to_string).collect();
            assert_eq!(
                lines[usize::from(with.status.y)].trim(),
                message,
                "{width}: {lines:?}"
            );
        }
    }

    #[test]
    fn the_settings_show_the_shortcut_and_whether_it_is_the_default() {
        let mut f = fixture();
        f.app.screen = Screen::Settings;
        let buffer = render(&f.app);
        assert_has(&buffer, " Configurações ");
        // In the column on the left (40 columns), word wrapped (NS-38).
        let column = |buffer: &Buffer| {
            (1..6)
                .map(|y| list_row(buffer, y))
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert!(
            column(&buffer)
                .contains("Atalho para alternar entre a lista e o terminal: Ctrl+\\ (padrão)"),
            "{}",
            text(&buffer)
        );
        assert_eq!(
            last_line(&buffer).trim(),
            "t trocar atalho · p atalho padrão · c Claude · x Codex · m preferido · a auto · Esc voltar · q sair"
        );
        f.app.shortcut = Shortcut::from_db("alt+x").unwrap();
        f.app.shortcut_stored = true;
        let buffer = render(&f.app);
        assert!(column(&buffer).contains("Atalho para alternar entre a lista e o terminal: Alt+X"));
        assert!(find(&buffer, "(padrão)").is_none());
    }

    #[test]
    fn engines_in_settings() {
        let mut f = fixture();
        f.app.screen = Screen::Settings;
        for (claude, codex, choice, active, preferred) in [
            (true, true, None, "Claude, Codex (automático)", "Claude"),
            (false, true, None, "Codex (automático)", "Codex"),
            (
                false,
                false,
                None,
                "nenhum encontrado no PATH (automático)",
                "nenhum",
            ),
            (
                true,
                false,
                Some("claude,codex"),
                "Claude, Codex (fora do PATH)",
                "Claude",
            ),
            (
                false,
                true,
                Some("claude"),
                "Claude (fora do PATH)",
                "Claude",
            ),
        ] {
            f.app.deps.claude = claude;
            f.app.deps.codex = codex;
            f.app.engines.chosen = choice.and_then(crate::engines::parse);
            let buffer = render(&f.app);
            let column = (1..10)
                .map(|y| list_row(&buffer, y))
                .collect::<Vec<_>>()
                .join(" ");
            assert!(
                column.contains(&format!(
                    "Motores ativos: {active} Motor preferido: {preferred}"
                )),
                "{column}"
            );
        }
    }

    #[test]
    fn the_settings_show_the_version_under_the_shortcut() {
        let mut f = fixture();
        f.app.screen = Screen::Settings;
        let buffer = render(&f.app);
        let rows: Vec<String> = (1..8).map(|y| list_row(&buffer, y)).collect();
        let shortcut = rows
            .iter()
            .position(|row| row.contains("Atalho para alternar"))
            .unwrap_or_else(|| panic!("{rows:?}"));
        let version = rows
            .iter()
            .position(|row| row.trim() == format!("Versão: {}", crate::version::long()))
            .unwrap_or_else(|| panic!("{rows:?}"));
        assert!(version > shortcut, "{rows:?}");
    }

    #[test]
    fn the_capture_asks_for_the_key_then_for_it_again() {
        let mut f = fixture();
        f.app.screen = Screen::Settings;
        f.app.dialog = Some(Dialog::CaptureShortcut { first: None });
        let buffer = render(&f.app);
        assert_has(&buffer, " Trocar atalho ");
        assert_has(&buffer, "Aperte a tecla do novo atalho. Esc cancela.");
        assert_eq!(last_line(&buffer).trim(), "Esc cancelar");
        f.app.dialog = Some(Dialog::CaptureShortcut {
            first: Shortcut::from_db("ctrl+]"),
        });
        assert_has(&render(&f.app), "Aperte Ctrl+] de novo para confirmar.");
    }

    /// NS-57, D4/D5: releasing and jailing again ask `(s/N)` in a red thick border, with no cyan
    /// cell; the text says the action, that the agent restarts and, to release, that it goes
    /// without the protection of the jail.
    #[test]
    fn the_jail_toggle_dialogs_are_red_and_say_what_happens() {
        let (mut f, _) = with_running(&["alfa"]);
        f.app.focus = Focus::List;
        for (release, text, keys) in [
            (
                true,
                "Liberar o agente alfa · Dev · NS-1 da jail? Ele reinicia e fica SEM a proteção \
                 da jail até fechar. (s/N)",
                "s liberar · qualquer outra tecla cancela",
            ),
            (
                false,
                "Prender o agente alfa · Dev · NS-1 na jail de novo? Ele reinicia e volta para a \
                 jail do projeto. (s/N)",
                "s prender · qualquer outra tecla cancela",
            ),
        ] {
            f.app.dialog = Some(Dialog::ConfirmJailToggle {
                id: 1,
                name: "alfa · Dev · NS-1".into(),
                release,
            });
            let buffer = render(&f.app);
            assert!(flat(&buffer).contains(text), "{release}: {}", flat(&buffer));
            assert_eq!(last_line(&buffer).trim(), keys, "{release}");
            let corners = all_of(&buffer, "┏");
            assert_eq!(corners.len(), 1, "{release}");
            let (x, y) = corners[0];
            assert_border_color(&buffer, (x, y), "┏", Some(IRREVERSIBLE_COLOR));
            assert_border_color(&buffer, (x, y + 1), "┃", Some(IRREVERSIBLE_COLOR));
            assert!(
                buffer.content.iter().all(|cell| cell.fg != FOCUS_COLOR),
                "{release}: no cyan cell"
            );
        }
        let mut title = |release| {
            f.app.dialog = Some(Dialog::ConfirmJailToggle {
                id: 1,
                name: "a".into(),
                release,
            });
            flat(&render(&f.app))
        };
        assert!(title(true).contains(" Liberar da jail "));
        assert!(title(false).contains(" Prender na jail "));
    }

    #[test]
    fn the_confirmations_of_ending_one_and_quitting() {
        let (mut f, _) = with_running(&["alfa", "beta", "alfa2"]);
        f.app.focus = Focus::List;
        f.app.agents[2].project = "alfa".into();
        f.app.dialog = Some(Dialog::ConfirmEndAgent {
            id: 1,
            name: "alfa · Dev · NS-1".into(),
        });
        let buffer = render(&f.app);
        assert_has(&buffer, " Encerrar agente ");
        assert!(flat(&buffer).contains("Encerrar o agente alfa · Dev · NS-1? (s/N)"));
        assert_eq!(
            last_line(&buffer).trim(),
            "s encerrar · qualquer outra tecla cancela"
        );
        f.app.dialog = Some(Dialog::ConfirmQuit);
        let buffer = render(&f.app);
        assert_has(&buffer, " Sair do nick ");
        assert!(
            flat(&buffer)
                .contains("Há 3 agentes ativos (alfa, beta). Encerrar todos e sair? (s/N)"),
            "the projects without repeats, in order: {}",
            flat(&buffer)
        );
        assert_eq!(
            last_line(&buffer).trim(),
            "s encerrar e sair · qualquer outra tecla cancela"
        );
        let (mut f, _) = with_running(&["solo"]);
        f.app.focus = Focus::List;
        f.app.dialog = Some(Dialog::ConfirmQuit);
        assert!(flat(&render(&f.app)).contains("Há 1 agente ativo (solo). Encerrar e sair? (s/N)"));
    }

    #[test]
    fn a_dialog_is_centered_over_the_whole_body() {
        let (mut f, _) = with_running(&["proj"]);
        f.app.focus = Focus::List;
        f.app.dialog = Some(Dialog::ConfirmQuit);
        let buffer = render(&f.app);
        let (_, x) = find(&buffer, "Sair do nick").unwrap();
        assert!(x < 40, "the box starts over the list: {x}");
        let (y, _) = find(&buffer, "Há 1 agente").unwrap();
        let row = text(&buffer)
            .lines()
            .nth(usize::from(y))
            .unwrap()
            .to_string();
        assert!(row.chars().count() > 70, "and spans the panel: {row:?}");
    }

    /// Review NS-34, P1: the terminal keeps its size when the focus toggles, the list changes,
    /// a mark comes or a dialog opens (each change of size redraws every claude and marks the
    /// hidden ones).
    #[test]
    fn the_terminal_keeps_its_size_whatever_the_focus_the_marks_and_the_dialog() {
        let (mut f, _) = with_running(&["proj", "fora"]);
        for (width, height) in [(100, 30), (50, 30), (140, 40)] {
            let area = Rect::new(0, 0, width, height);
            let mut sizes = Vec::new();
            // The tree with both filters and the settings (NS-38; before, LIST_SCREENS).
            for (screen, show_hidden) in [
                (Screen::Tree, false),
                (Screen::Tree, true),
                (Screen::Settings, false),
            ] {
                for focus in [Focus::Terminal, Focus::List] {
                    for unseen in [false, true] {
                        for dialog in [None, Some(Dialog::ConfirmQuit)] {
                            f.app.screen = screen;
                            f.app.tree.show_hidden = show_hidden;
                            f.app.focus = focus;
                            f.app.agents[0].unseen = unseen;
                            f.app.dialog = dialog.filter(|_| focus == Focus::List);
                            sizes.push(layout(&f.app, area).terminal);
                        }
                    }
                }
            }
            assert!(
                sizes.iter().all(|s| *s == sizes[0]),
                "{width}x{height}: {sizes:?}"
            );
        }
        // Without agents, the help takes only the rows it needs, as before the NS-34 (the help
        // of the module takes two at 100 columns, and two at 140 since the `d` of the NS-54; one
        // at 160).
        let f = fixture();
        assert_eq!(layout(&f.app, Rect::new(0, 0, 100, 30)).help.height, 2);
        assert_eq!(layout(&f.app, Rect::new(0, 0, 140, 30)).help.height, 2);
        assert_eq!(layout(&f.app, Rect::new(0, 0, 160, 30)).help.height, 1);
    }

    /// Review NS-34, P2: the PTY of a new agent is born with the size `layout` gives it once
    /// it is open.
    #[test]
    fn a_new_agent_is_born_with_the_size_of_its_panel() {
        use crate::variants::Choice;
        for names in [&["proj"][..], &["proj", "fora"][..], &["fora", "proj"][..]] {
            check_pty_size(names, Rect::new(0, 0, 100, 30), "", &Choice::Outside);
        }
        const EFFORT: &str = "STAGE_EFFORTS=\"development:claude=high\"\n";
        let both = format!("{EFFORT}STAGE_MODELS=\"development:claude=gpt-6.3-astra\"\n");
        for (width, height) in [(80, 24), (120, 30)] {
            for config in [EFFORT, both.as_str()] {
                for choice in [Choice::Outside, Choice::Default] {
                    check_pty_size(&["proj"], Rect::new(0, 0, width, height), config, &choice);
                }
            }
        }
    }

    fn check_pty_size(names: &[&str], area: Rect, config: &str, choice: &crate::variants::Choice) {
        let (last, previous) = names.split_last().unwrap();
        let (mut f, root) = with_running(previous);
        let jail = !last.starts_with("fora");
        let db = Db::open(&root.join("nick.db")).unwrap();
        let dir = root.join(last);
        std::fs::create_dir_all(dir.join(".nick")).unwrap();
        std::fs::write(dir.join(".nick/nick.conf"), config).unwrap();
        let project = db
            .insert_project("auto_scrum", last, dir.to_str().unwrap())
            .unwrap();
        let ticket = db
            .insert_ticket(project.id, "NS-1", false, "t", None)
            .unwrap();
        f.app.refresh_tree();
        f.app.focus = Focus::List;
        f.app.status = Some("palavra ".repeat(30));
        let mut launcher = NoSpawn {
            panel: Some(new_agent_panel(&f.app, area)),
            born: None,
        };
        let check = |app: &App, launcher: &NoSpawn, phase: &str| {
            let agent = app.shown_agent().unwrap();
            assert_eq!(agent.name, format!("{last} · Dev · NS-1"));
            let actual = agent_area(app, area, agent);
            println!(
                "{phase} {}x{} {config:?} {choice:?}: {:?} -> {actual:?}",
                area.width, area.height, launcher.born
            );
            assert_eq!(launcher.born, Some(actual), "{names:?}");
            if config.is_empty() {
                assert_eq!(
                    actual,
                    terminal_in_panel(launcher.panel.unwrap(), &agent.name)
                );
            }
            agent.id
        };
        f.app.open_agent(
            &dir,
            &(&ticket).into(),
            crate::app::Opening::Prompt {
                variant: choice,
                suggestion: None,
                kind: StageType::Development,
                engine: crate::agents::Engine::Claude,
                log: Path::new("/log.md"),
                checks: None,
            },
            precheck(jail),
            &mut launcher,
        );
        let id = check(&f.app, &launcher, "open");
        f.app.agent_ended(id, 0);
        let agent = db.get_agent(id).unwrap().unwrap();
        launcher.panel = Some(new_agent_panel(&f.app, area));
        launcher.born = None;
        f.app.resume_agent(
            &dir,
            &agent,
            &agent.session_id,
            precheck(jail),
            crate::app::ResumeJail::AsConfig,
            &mut launcher,
        );
        assert_eq!(check(&f.app, &launcher, "resume"), id);
    }

    // ---- the stage on the list, the ticket screen and its dialogs (NS-36) ----

    use crate::db::StageChangeRow;
    use crate::tickets::TicketStage;

    fn staged(id: i64, key: &str, title: &str, stage: &str, hidden: bool) -> Ticket {
        Ticket {
            stage: stage.into(),
            ..ticket(id, key, title, false, hidden)
        }
    }

    fn change(from: &str, to: &str, at: &str) -> StageChangeRow {
        sourced(from, to, "operator", at)
    }

    fn sourced(from: &str, to: &str, source: &str, at: &str) -> StageChangeRow {
        StageChangeRow {
            from_stage: from.into(),
            to_stage: to.into(),
            source: source.into(),
            reason: None,
            changed_at: at.into(),
        }
    }

    #[test]
    fn the_dialogs_of_the_stage_and_of_the_id() {
        let mut f = fixture();
        let t = staged(1, "NS-12", "Título do ticket", "development", false);
        f.app.dialog = Some(Dialog::ChooseTicketStage {
            ticket: t.clone(),
            index: 4,
        });
        let buffer = render(&f.app);
        assert_has(&buffer, " Mudar etapa ");
        assert_has(&buffer, "Ticket NS-12 — Título do ticket");
        // Aberto first (NS-45), the six in the order of the flow.
        let (open, _) = find(&buffer, "  Aberto").unwrap();
        let (po, _) = find(&buffer, "  PO").unwrap();
        assert_eq!(po, open + 1);
        assert_has(&buffer, "  Dev (atual)");
        assert_has(&buffer, "> Review");
        assert_has(&buffer, "  Concluído");
        assert_eq!(
            last_line(&buffer).trim(),
            "↑/↓ escolher · Enter escolher · Esc cancelar"
        );
        f.app.dialog = Some(Dialog::ConfirmStageChange {
            ticket: t.clone(),
            to: TicketStage::Done,
            reason: None,
            live: Vec::new(),
        });
        let buffer = render(&f.app);
        assert!(
            flat(&buffer).contains("Mudar a etapa do ticket NS-12 de Dev para Concluído? (s/N)"),
            "{}",
            flat(&buffer)
        );
        assert_eq!(
            last_line(&buffer).trim(),
            "s mudar · qualquer outra tecla cancela"
        );
        f.app.dialog = Some(Dialog::EditId {
            ticket: t.clone(),
            input: "NS-1".into(),
        });
        let buffer = render(&f.app);
        assert_has(&buffer, " Editar ID ");
        assert_has(&buffer, "Novo ID do ticket (ex: SC-123):");
        assert_eq!(last_line(&buffer).trim(), "Enter confirmar · Esc cancelar");
        for (moves, expected) in [
            (
                false,
                "Trocar o ID NS-12 por NS-99? A branch do git, o ticket no Jira e os agentes \
                 já registrados não mudam. (s/N)",
            ),
            (
                true,
                "Trocar o ID NS-12 por NS-99? A pasta .nick/docs/NS-12/ será renomeada para \
                 .nick/docs/NS-99/. A branch do git, o ticket no Jira e os agentes já \
                 registrados não mudam. (s/N)",
            ),
        ] {
            f.app.dialog = Some(Dialog::ConfirmEditId {
                ticket: t.clone(),
                new: "NS-99".into(),
                moves,
            });
            let buffer = render(&f.app);
            assert!(flat(&buffer).contains(expected), "{}", flat(&buffer));
            assert_eq!(
                last_line(&buffer).trim(),
                "s trocar · qualquer outra tecla cancela"
            );
        }
    }

    #[test]
    fn the_form_shows_the_warning_of_the_missing_plan_in_yellow() {
        let mut f = form(StageType::Development, &[" NS-1 ", ""], 1);
        let buffer = render(&f.app);
        assert!(
            find(&buffer, "Aviso:").is_none(),
            "no warning when not missing"
        );
        if let Some(Dialog::StageForm { plan_missing, .. }) = f.app.dialog.as_mut() {
            *plan_missing = true;
        }
        let buffer = render(&f.app);
        let warning = "Aviso: não existe .nick/docs/NS-1/plan.md. Informe outro caminho no \
                       campo do plano, ou siga sem ele.";
        assert!(flat(&buffer).contains(warning), "{}", flat(&buffer));
        let (y, x) = find(&buffer, "Aviso:").unwrap();
        assert_eq!(buffer[(x, y)].fg, Color::Yellow);
        let (fields, _) = find(&buffer, "ID do Jira").unwrap();
        assert!(y < fields, "above the fields");
    }

    // ---- the focused panel (NS-37) ----

    /// `block` drawn alone over `width`x`height`.
    fn render_block(block: Block<'static>, width: u16, height: u16) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| frame.render_widget(block, frame.area()))
            .unwrap();
        terminal.backend().buffer().clone()
    }

    /// The border at `pos` is `symbol`, thick and in `FOCUS_COLOR` (`thick`), or plain, dim and
    /// without a color: `assert_border_color` with `FOCUS_COLOR` when `thick` (NS-46).
    fn assert_border(buffer: &Buffer, pos: (u16, u16), thick: bool, symbol: &str) {
        assert_border_color(buffer, pos, symbol, thick.then_some(FOCUS_COLOR));
    }

    /// The border at (`x`, `y`) is `symbol`, thick and in `color` without DIM (`Some`), or plain,
    /// dim and without a color (`None`; NS-46).
    fn assert_border_color(
        buffer: &Buffer,
        (x, y): (u16, u16),
        symbol: &str,
        color: Option<Color>,
    ) {
        let cell = &buffer[(x, y)];
        assert_eq!(cell.symbol(), symbol, "({x}, {y})\n{}", text(buffer));
        if let Some(color) = color {
            assert_eq!(cell.fg, color, "({x}, {y})");
            assert!(!cell.modifier.contains(Modifier::DIM), "({x}, {y})");
        } else {
            assert_eq!(cell.fg, Color::Reset, "({x}, {y}) without a color");
            assert!(cell.modifier.contains(Modifier::DIM), "({x}, {y})");
        }
    }

    #[test]
    fn the_focused_block_is_thick_and_cyan_the_other_plain_and_dim() {
        assert_eq!(FOCUS_COLOR, Color::Cyan);
        let buffer = render_block(pane_block(true), 6, 4);
        assert_border(&buffer, (0, 0), true, "┏");
        assert_border(&buffer, (5, 0), true, "┓");
        assert_border(&buffer, (0, 3), true, "┗");
        assert_border(&buffer, (5, 3), true, "┛");
        assert_border(&buffer, (2, 0), true, "━");
        assert_border(&buffer, (0, 1), true, "┃");
        assert_border(&buffer, (5, 2), true, "┃");
        let buffer = render_block(pane_block(false), 6, 4);
        assert_border(&buffer, (0, 0), false, "┌");
        assert_border(&buffer, (5, 0), false, "┐");
        assert_border(&buffer, (0, 3), false, "└");
        assert_border(&buffer, (5, 3), false, "┘");
        assert_border(&buffer, (2, 3), false, "─");
        assert_border(&buffer, (0, 2), false, "│");
        assert_border(&buffer, (5, 1), false, "│");
        // Both take one cell: the inside is the same.
        let area = Rect::new(3, 2, 10, 8);
        assert_eq!(pane_block(true).inner(area), pane_block(false).inner(area));
        assert_eq!(pane_block(true).inner(area), Block::bordered().inner(area));
    }

    #[test]
    fn the_focused_panel_has_the_thick_cyan_border() {
        let (mut f, _) = with_running(&["proj"]);
        // The focus on the terminal: the panel of the agent thick and cyan, the list plain.
        let buffer = render_at(&f.app, 100, 30, None);
        assert_border(&buffer, (40, 0), true, "┏");
        assert_border(&buffer, (99, 0), true, "┓");
        assert_border(&buffer, (99, 10), true, "┃");
        // The bottom one row up since the NS-54 (the help keeps three rows).
        assert_border(&buffer, (40, 25), true, "┗");
        assert_border(&buffer, (0, 0), false, "┌");
        assert_border(&buffer, (39, 10), false, "│");
        // The focus on the list: the other way around.
        f.app.focus = Focus::List;
        let buffer = render_at(&f.app, 100, 30, None);
        assert_border(&buffer, (0, 0), true, "┏");
        assert_border(&buffer, (39, 10), true, "┃");
        assert_border(&buffer, (0, 25), true, "┗");
        assert_border(&buffer, (40, 0), false, "┌");
        assert_border(&buffer, (99, 10), false, "│");
        // The title of the tree stays on the border.
        assert_has(&buffer, " Navegação ");
    }

    #[test]
    fn every_list_screen_shows_where_the_focus_is() {
        let (mut f, _) = with_running(&["proj"]);
        // The tree with both filters and the settings (NS-38; before, LIST_SCREENS).
        for (screen, show_hidden) in [
            (Screen::Tree, false),
            (Screen::Tree, true),
            (Screen::Settings, false),
        ] {
            for focus in [Focus::List, Focus::Terminal] {
                f.app.screen = screen;
                f.app.tree.show_hidden = show_hidden;
                f.app.focus = focus;
                let on_list = focus == Focus::List;
                let buffer = render_at(&f.app, 100, 30, None);
                let corner = if on_list { "┏" } else { "┌" };
                let side = if on_list { "┃" } else { "│" };
                let panel = if on_list { "┌" } else { "┏" };
                assert_border(&buffer, (0, 0), on_list, corner);
                assert_border(&buffer, (39, 5), on_list, side);
                assert_border(&buffer, (40, 0), !on_list, panel);
            }
        }
    }

    /// The border takes a cell on each side of the panel (NS-37): the terminal (the size of the
    /// PTY) is inside it, whatever the size, without an underflow on a tiny panel.
    #[test]
    fn the_terminal_is_inside_the_border_of_the_panel() {
        let name = "proj · Dev · NS-1";
        let panel = Rect::new(40, 0, 60, 27);
        // NS-57, D11: below the two rows of the header (the warning out of the jail wraps at 58
        // columns), whatever the jail; (41, 2, 58, 24) in the jail before.
        assert_eq!(terminal_in_panel(panel, name), Rect::new(41, 3, 58, 23));
        for panel in [
            Rect::new(40, 0, 60, 27),
            Rect::new(5, 3, 20, 10),
            Rect::new(0, 0, 3, 3),
            Rect::new(0, 0, 2, 2),
            Rect::new(0, 0, 1, 1),
            Rect::new(0, 0, 0, 0),
            Rect::new(0, 0, 50, 1),
        ] {
            for jail in [true, false] {
                let inner = Block::bordered().inner(panel);
                let terminal = terminal_in_panel(panel, name);
                assert_eq!(terminal.union(inner), inner, "{panel:?} {jail}");
                assert_eq!((terminal.x, terminal.width), (inner.x, inner.width));
                assert_eq!(terminal.bottom(), inner.bottom(), "{panel:?} {jail}");
            }
        }
        // agent_area, the size of each PTY, comes from the same count.
        let (f, _) = with_running(&["proj", "fora"]);
        let area = Rect::new(0, 0, 100, 30);
        let panel = layout(&f.app, area).panel;
        for agent in f.app.agents() {
            assert_eq!(
                agent_area(&f.app, area, agent),
                terminal_in_panel(panel, &agent.name)
            );
        }
    }

    /// NS-57, D11: the header has the height of its version out of the jail, in the jail too
    /// (capped as before: a third of the panel, at least 1), so the terminal of an agent has the
    /// same size in the jail and out of it, for the same name and panel. At 40 columns inside the
    /// border, the warning wraps in 2 rows; at 20, in 4 (capped at 3 in a panel of 9 rows).
    #[test]
    fn the_size_of_the_terminal_does_not_depend_on_the_jail() {
        let name = "proj · Dev · NS-1";
        let mut wrapped = Vec::new();
        for width in [12, 22, 32, 42, 60, 80, 100, 140] {
            for height in [1, 3, 9, 27, 40] {
                let panel = Rect::new(40, 0, width, height);
                let terminal = terminal_in_panel(panel, name);
                let inner = Block::bordered().inner(panel);
                let off = header_lines(name, false, inner.width).len();
                let on = header_lines(name, true, inner.width).len();
                assert!(on <= off, "the warning is the longer: {panel:?}");
                let cap = usize::from((inner.height / 3).max(1).min(inner.height));
                assert_eq!(
                    usize::from(terminal.y - inner.y),
                    off.max(on).min(cap),
                    "the height out of the jail, capped, in the jail too: {panel:?}"
                );
                wrapped.push(off);
            }
        }
        for rows in [2, 3, 4] {
            assert!(wrapped.contains(&rows), "control: {rows} rows: {wrapped:?}");
        }
    }

    /// NS-63, D1: the terminal of an agent is where `terminal_in_panel` says, whatever its title
    /// (none, short or huge), in the jail and out of it: the program's cursor at (0, 0) is drawn
    /// on the first row of that terminal, never pushed down by the title.
    #[test]
    fn the_size_of_the_terminal_does_not_depend_on_the_title() {
        let name = "proj · Dev · NS-1";
        let huge = "Um título enorme que não cabe em lugar nenhum ".repeat(6);
        let mut cut = false;
        for (width, height) in [(22, 30), (42, 30), (60, 24), (100, 30), (140, 40)] {
            let panel = Rect::new(0, 0, width, height);
            let terminal = terminal_in_panel(panel, name);
            for jail in [true, false] {
                for title in [None, Some("Curto"), Some(huge.as_str())] {
                    let mut screen = Terminal::new(TestBackend::new(width, height)).unwrap();
                    let parser = vt100::Parser::new(terminal.height, terminal.width, 0);
                    screen
                        .draw(|frame| {
                            draw_agent(frame, panel, name, title, jail, true, Some(parser.screen()))
                        })
                        .unwrap();
                    let buffer = screen.backend().buffer().clone();
                    let case = format!("{panel:?} {jail} {title:?}");
                    assert_eq!(
                        buffer[(terminal.x, terminal.y)].symbol(),
                        "█",
                        "{case}\n{}",
                        text(&buffer)
                    );
                    cut |= title.is_some_and(|t| t.len() > 100) && text(&buffer).contains('…');
                }
            }
        }
        assert!(cut, "control: the huge title is drawn, cut");
    }

    /// NS-57, D11: in the jail, the rows the header has to spare are blank, below the first one,
    /// with `na jail`; the terminal starts below them, where it starts out of the jail. NS-63:
    /// blank without a title (`None`, as here); with one, they may get the rest of the title.
    #[test]
    fn the_header_in_the_jail_leaves_its_extra_rows_blank() {
        let name = "proj · Dev · NS-1";
        let draw = |jail: bool| {
            let mut terminal = Terminal::new(TestBackend::new(42, 30)).unwrap();
            let parser = vt100::Parser::new(30, 40, 0);
            terminal
                .draw(|frame| {
                    draw_agent(
                        frame,
                        frame.area(),
                        name,
                        None,
                        jail,
                        true,
                        Some(parser.screen()),
                    )
                })
                .unwrap();
            terminal.backend().buffer().clone()
        };
        let (jailed, off) = (draw(true), draw(false));
        assert_eq!(inside_row(&jailed, 1), "proj · Dev · NS-1 · na jail");
        assert_eq!(inside_row(&jailed, 2), "", "a blank row in the jail");
        assert!(
            inside_row(&off, 2).contains("direto no seu shell."),
            "control"
        );
        assert_eq!(terminal_in_panel(Rect::new(0, 0, 42, 30), name).y, 3);
        // The cursor of the program, at (0, 0) of the terminal, on the same row in both.
        assert_eq!(jailed[(1, 3)].symbol(), "█");
        assert_eq!(off[(1, 3)].symbol(), "█");
    }

    /// The program's cursor at (0, 0) is drawn on the first cell of the terminal, inside the
    /// border (NS-37).
    #[test]
    fn the_cursor_of_the_program_is_inside_the_border() {
        let (f, _) = with_running(&["proj"]);
        let areas = layout(&f.app, Rect::new(0, 0, 100, 30));
        let parser = vt100::Parser::new(areas.terminal.height, areas.terminal.width, 0);
        let buffer = render_at(&f.app, 100, 30, Some(parser.screen()));
        assert_eq!(buffer[(areas.terminal.x, areas.terminal.y)].symbol(), "█");
        // NS-57, D11: below the two rows of the header (one in the jail before).
        assert_eq!((areas.terminal.x, areas.terminal.y), (41, 3));
        assert_eq!(buffer[(40, 2)].symbol(), "┃", "the border stays");
    }

    /// The mouse goes to the program with the coordinates of the terminal; over the border it
    /// is outside the terminal, so it is dropped (NS-37).
    #[test]
    fn the_mouse_over_the_border_goes_nowhere() {
        use crate::app::{Action, AgentTerm};
        use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
        let (mut f, _) = with_running(&["proj"]);
        let terminal = layout(&f.app, Rect::new(0, 0, 100, 30)).terminal;
        let event = |kind, column, row| MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        };
        let click = |column, row| event(MouseEventKind::Down(MouseButton::Left), column, row);
        let wheel = |column, row| event(MouseEventKind::ScrollUp, column, row);
        // Without the mouse asked by the program, the wheel scrolls only over the terminal (NS-57,
        // D11: from the row 3, below the two rows of the header; the row 2 before).
        assert_ne!(f.app.handle_mouse(&wheel(41, 3), terminal), Action::None);
        for (column, row) in [(40, 5), (99, 5), (60, 0), (60, 26)] {
            assert_eq!(
                f.app.handle_mouse(&wheel(column, row), terminal),
                Action::None
            );
        }
        f.app.agent_term = AgentTerm {
            mouse_mode: vt100::MouseProtocolMode::PressRelease,
            mouse_encoding: vt100::MouseProtocolEncoding::Sgr,
            ..AgentTerm::default()
        };
        assert_eq!(
            f.app.handle_mouse(&click(41, 3), terminal),
            Action::Send(b"\x1b[<0;1;1M".to_vec()),
            "the first cell below the header is the program's (1, 1)"
        );
        for (column, row) in [(40, 5), (99, 5), (60, 0), (60, 1), (60, 2), (60, 26)] {
            assert_eq!(
                f.app.handle_mouse(&click(column, row), terminal),
                Action::None,
                "({column}, {row})"
            );
        }
    }

    // ---- the focus border on the dialogs (NS-46) ----

    use crate::app::tests::{one_of_each_dialog, variant};

    /// The symbols of a thick border.
    const THICK: [&str; 6] = ["┏", "┓", "┗", "┛", "━", "┃"];

    /// Where `symbol` is on the screen, every time.
    fn all_of(buffer: &Buffer, symbol: &str) -> Vec<(u16, u16)> {
        let area = buffer.area;
        (0..area.height)
            .flat_map(|y| (0..area.width).map(move |x| (x, y)))
            .filter(|&pos| buffer[pos].symbol() == symbol)
            .collect()
    }

    /// The color of the border of `dialog` (NS-57: red also for the one that touches the jail).
    fn color_of(dialog: &Dialog) -> Color {
        if dialog.irreversible() || dialog.touches_jail() {
            IRREVERSIBLE_COLOR
        } else {
            FOCUS_COLOR
        }
    }

    #[test]
    fn the_dialog_block_is_the_focused_pane_block_cyan_or_red() {
        assert_eq!(IRREVERSIBLE_COLOR, Color::Red);
        let dialogs = one_of_each_dialog();
        let common = dialogs
            .iter()
            .find(|d| variant(d) == "ConfirmQuit")
            .unwrap();
        let removal = dialogs
            .iter()
            .find(|d| variant(d) == "ConfirmRemove")
            .unwrap();
        // A common dialog: the very block of the focused panel, not a copied style.
        assert_eq!(dialog_block(common), pane_block(true));
        for (dialog, color) in [(common, FOCUS_COLOR), (removal, IRREVERSIBLE_COLOR)] {
            let buffer = render_block(dialog_block(dialog), 6, 4);
            for (pos, symbol) in [
                ((0, 0), "┏"),
                ((5, 0), "┓"),
                ((0, 3), "┗"),
                ((5, 3), "┛"),
                ((2, 0), "━"),
                ((3, 3), "━"),
                ((0, 1), "┃"),
                ((5, 2), "┃"),
            ] {
                assert_border_color(&buffer, pos, symbol, Some(color));
            }
            // The red replaces the cyan: no cell of the border is left cyan under it.
            if color == IRREVERSIBLE_COLOR {
                assert!(buffer.content.iter().all(|cell| cell.fg != FOCUS_COLOR));
            }
            // The same size as any border.
            let area = Rect::new(3, 2, 10, 8);
            assert_eq!(
                dialog_block(dialog).inner(area),
                Block::bordered().inner(area)
            );
        }
    }

    #[test]
    fn every_dialog_has_the_focus_border_and_only_it() {
        let (mut running, _) = with_running(&["proj"]);
        running.app.focus = Focus::List;
        let (mut alone, _) = with_tree();
        for (f, agent) in [(&mut running, true), (&mut alone, false)] {
            for dialog in one_of_each_dialog() {
                let name = variant(&dialog);
                let color = color_of(&dialog);
                let prompt = matches!(dialog, Dialog::ConfirmPrompt { .. } | Dialog::Usage { .. });
                f.app.dialog = Some(dialog);
                let buffer = render_at(&f.app, 100, 30, None);
                // One focus border on the screen: the dialog's.
                let corners = all_of(&buffer, "┏");
                assert_eq!(corners.len(), 1, "{name} {agent}\n{}", text(&buffer));
                let corner = corners[0];
                assert_border_color(&buffer, corner, "┏", Some(color));
                if prompt {
                    // It covers the screen: the box from (1, 1), and nothing thick outside it.
                    assert_eq!(corner, (1, 1), "{name}");
                    let end = all_of(&buffer, "┛");
                    assert_eq!(end.len(), 1, "{name}");
                    let (right, bottom) = end[0];
                    for symbol in THICK {
                        for (x, y) in all_of(&buffer, symbol) {
                            assert!(
                                (1..=right).contains(&x) && (1..=bottom).contains(&y),
                                "{name}: {symbol} at ({x}, {y})\n{}",
                                text(&buffer)
                            );
                        }
                    }
                    let (x, y) = corner;
                    assert_border_color(&buffer, (x, y + 1), "┃", Some(color));
                } else {
                    // The list and the panel on the right, behind it, without the focus.
                    assert_border(&buffer, (0, 0), false, "┌");
                    assert_border(&buffer, (40, 0), false, "┌");
                }
            }
        }
    }

    #[test]
    fn the_focus_border_goes_back_when_the_dialog_closes() {
        let (mut f, _) = with_running(&["proj"]);
        // The focus on the list.
        f.app.focus = Focus::List;
        f.app.dialog = Some(Dialog::ConfirmQuit);
        let buffer = render_at(&f.app, 100, 30, None);
        assert_border(&buffer, (0, 0), false, "┌");
        assert_border(&buffer, (40, 0), false, "┌");
        f.app.dialog = None;
        let buffer = render_at(&f.app, 100, 30, None);
        assert_border(&buffer, (0, 0), true, "┏");
        assert_border(&buffer, (40, 0), false, "┌");
        // The focus on the terminal (forced: the App opens no dialog there today): the dialog
        // comes first anyway, and the panel gets the border back when it closes.
        f.app.focus = Focus::Terminal;
        f.app.dialog = Some(Dialog::ConfirmQuit);
        let buffer = render_at(&f.app, 100, 30, None);
        assert_border(&buffer, (0, 0), false, "┌");
        assert_border(&buffer, (40, 0), false, "┌");
        assert_eq!(all_of(&buffer, "┏").len(), 1, "{}", text(&buffer));
        f.app.dialog = None;
        let buffer = render_at(&f.app, 100, 30, None);
        assert_border(&buffer, (0, 0), false, "┌");
        assert_border(&buffer, (40, 0), true, "┏");
    }

    #[test]
    fn the_removal_dialog_is_red_and_the_others_cyan() {
        let (mut f, _) = with_running(&["proj"]);
        f.app.focus = Focus::List;
        for dialog in one_of_each_dialog() {
            let name = variant(&dialog);
            let color = match name.as_str() {
                "ConfirmRemove" => Color::Red,
                "ConfirmHide" => Color::Cyan,
                _ => continue,
            };
            f.app.dialog = Some(dialog);
            let buffer = render_at(&f.app, 100, 30, None);
            let (y, x) = find(&buffer, "┏").expect(&name);
            assert_border_color(&buffer, (x, y), "┏", Some(color));
            assert_border_color(&buffer, (x, y + 1), "┃", Some(color));
        }
    }

    // ---- the tree (NS-38) ----

    use crate::modules::ModuleKind;
    use crate::tree::NodeId;

    const MODULE: NodeId = NodeId::Module(ModuleKind::AutoScrum);

    /// A database with the projects `alfa` (available) and `beta` (its folder missing). `alfa`
    /// has NS-1 "Um" (Tech Leader) with an ended Dev agent and a PO agent active in another
    /// nick, NS-2 "Dois" (done), NS-3 "Três" (hidden) and abcd1234 "Quatro" (provisional).
    /// The module, `alfa` and NS-1 open, the module selected.
    fn with_tree() -> (Fixture, PathBuf) {
        let mut f = fixture();
        let root = std::fs::canonicalize(f._tmp.path()).unwrap();
        let alfa = root.join("alfa");
        std::fs::create_dir_all(alfa.join(".nick")).unwrap();
        std::fs::write(alfa.join(".nick/nick.conf"), "").unwrap();
        let db = Db::open(&root.join("nick.db")).unwrap();
        let a = db
            .insert_project("auto_scrum", "alfa", alfa.to_str().unwrap())
            .unwrap();
        db.insert_project("auto_scrum", "beta", root.join("beta").to_str().unwrap())
            .unwrap();
        let sql = |query: &str, id: i64| {
            db.connection().execute(query, [id]).unwrap();
        };
        let t1 = db.insert_ticket(a.id, "NS-1", false, "Um", None).unwrap();
        sql(
            "UPDATE tickets SET stage = 'tech_leader' WHERE id = ?1",
            t1.id,
        );
        let t2 = db.insert_ticket(a.id, "NS-2", false, "Dois", None).unwrap();
        sql("UPDATE tickets SET stage = 'done' WHERE id = ?1", t2.id);
        let t3 = db.insert_ticket(a.id, "NS-3", false, "Três", None).unwrap();
        sql(
            "UPDATE tickets SET hidden_at = '2026-11-20T00:00:00Z' WHERE id = ?1",
            t3.id,
        );
        db.insert_ticket(a.id, "abcd1234", true, "Quatro", None)
            .unwrap();
        let ended = db
            .insert_agent(
                Owner::Ticket(t1.id),
                "development",
                "claude",
                "s-1",
                "alfa · Dev · NS-1",
                "NS-1",
                None,
            )
            .unwrap();
        db.stop_agent(ended.id).unwrap();
        sql(
            "UPDATE agents SET opened_at = '2026-11-19T21:46:05Z' WHERE id = ?1",
            ended.id,
        );
        let other = db
            .insert_agent(
                Owner::Ticket(t1.id),
                "po",
                "claude",
                "s-2",
                "alfa · PO · NS-1",
                "NS-1",
                None,
            )
            .unwrap();
        sql(
            "UPDATE agents SET opened_at = '2026-11-20T00:00:00Z' WHERE id = ?1",
            other.id,
        );
        f.app.refresh_tree();
        f.app.tree.open(MODULE);
        f.app.tree.open(NodeId::Project(a.id));
        f.app.tree.open(NodeId::Ticket(t1.id));
        f.app.refresh_tree();
        (f, root)
    }

    /// The node of the ticket `key`.
    fn tnode(app: &App, key: &str) -> NodeId {
        NodeId::Ticket(
            app.tickets
                .values()
                .flatten()
                .find(|t| t.key == key)
                .unwrap()
                .id,
        )
    }

    /// The cells of the list (the 40 columns on the left) of the row `y`, as text.
    fn list_row(buffer: &Buffer, y: u16) -> String {
        (1..LIST_WIDTH - 1)
            .map(|x| buffer[(x, y)].symbol().to_string())
            .collect::<String>()
            .trim_end()
            .to_string()
    }

    #[test]
    fn the_tree_starts_closed_on_the_module_with_its_panel_and_help() {
        let (mut f, _) = with_tree();
        f.app.tree = crate::tree::Tree::default();
        f.app.refresh_tree();
        let buffer = render(&f.app);
        assert_has(&buffer, " Navegação ");
        assert_eq!(list_row(&buffer, 1), "> ▸ ◆ auto_scrum");
        // The panel of the module on the right.
        assert_has(&buffer, " auto_scrum ");
        assert_has(&buffer, "Projetos: 2 (1 indisponíveis)");
        assert_has(&buffer, "Agentes vivos neste nick: 0");
        assert_eq!(
            help_text(&f.app),
            "↑/↓ mover · →/Enter abrir · ← fechar · a adicionar projeto · c configurações · \
             f mostrar ocultos · d esconder concluídos · v agentes ativos · q sair"
        );
        // Without a project: the text of before.
        let f = fixture();
        let buffer = render(&f.app);
        assert_eq!(list_row(&buffer, 1), ">   ◆ auto_scrum", "a leaf");
        assert_has(
            &buffer,
            "Nenhum projeto cadastrado. Pressione a para adicionar.",
        );
    }

    #[test]
    fn the_rows_are_indented_with_the_arrows_and_the_label_of_each_node() {
        let (f, _) = with_tree();
        let buffer = render_at(&f.app, 140, 30, None);
        let rows: Vec<String> = (1..10).map(|y| list_row(&buffer, y)).collect();
        assert_eq!(
            rows,
            [
                "> ▾ ◆ auto_scrum",
                "    ▾ ■ alfa",
                // By key, decreasing, the provisional last; the newest agent first (NS-64).
                "        NS-2  [✓ Concluído]  Dois",
                "      ▾ NS-1  [Tech Leader]  Um",
                "          PO  ativo em outro nick  Claude  2026-11-20 00:00",
                "          Dev  parado  Claude  2026-11-19 21:46",
                "        abcd1234  [Aberto]  Quatro  [provisório]",
                "      ■ beta  [indisponível: pasta não encontrada]",
                "",
            ]
            .map(|row| {
                // The end of a row is cut at the 38 columns inside the border (NS-34), and a
                // row not selected that does not fit ends in `…` since the NS-55.
                if row.chars().count() > 38 {
                    format!("{}…", row.chars().take(37).collect::<String>())
                } else {
                    row.to_string()
                }
            }),
            "{}",
            text(&buffer)
        );
    }

    #[test]
    fn the_styles_of_the_nodes() {
        let (mut f, _) = with_tree();
        f.app.tree.show_hidden = true;
        f.app.refresh_tree();
        let buffer = render_at(&f.app, 140, 30, None);
        let at = |needle| find(&buffer, needle).unwrap();
        let dim = |(y, x): (u16, u16)| buffer[(x, y)].modifier.contains(Modifier::DIM);
        assert!(!dim(at("alfa")));
        assert!(dim(at("beta  [indisponível")), "unavailable: dimmed");
        assert!(dim(at("NS-3  [Aberto]  Três  [oculto]")), "hidden: dimmed");
        assert!(!dim(at("NS-2")));
        assert!(dim(at("Dev  parado")), "not live: dimmed");
        assert!(dim(at("PO  ativo em outro nick")));
        let (y, x) = at("[✓ Concluído]");
        assert_eq!(buffer[(x + 1, y)].fg, Color::Green);
        let (y, x) = at("[Tech Leader]");
        assert_ne!(buffer[(x + 1, y)].fg, Color::Green);
        // The title says the filters.
        assert_has(&buffer, " Navegação (com ocultos) ");
        f.app.tree.only_active = true;
        f.app.refresh_tree();
        let buffer = render(&f.app);
        assert_has(&buffer, " Navegação (com ocultos) (só ativos) ");
        assert_has(&buffer, "Nenhum agente ativo.");
        f.app.tree.show_hidden = false;
        assert_has(&render(&f.app), " Navegação (só ativos) ");
    }

    #[test]
    fn the_icons_take_one_column() {
        // NS-73, D4: "East Asian Ambiguous", as the `●` of `● saída nova`; a wide symbol would
        // move the border and break the count of the room of the row.
        assert_eq!(MODULE_ICON, "◆");
        assert_eq!(PROJECT_ICON, "■");
        assert_eq!(Span::raw(MODULE_ICON).width(), 1);
        assert_eq!(Span::raw(PROJECT_ICON).width(), 1);
    }

    #[test]
    fn module_and_project_rows_show_their_icon_and_a_bold_name() {
        let (mut f, _) = with_tree();
        // A ticket selected: the selected row is all bold (`selected_style`).
        f.app.select(tnode(&f.app, "NS-2"));
        let buffer = render_at(&f.app, 140, 30, None);
        let module = screen_row(&f.app, MODULE);
        let alfa = screen_row(&f.app, node_starting(&f.app, "alfa"));
        let beta = screen_row(&f.app, node_starting(&f.app, "beta"));
        assert_eq!(list_row(&buffer, module), "  ▾ ◆ auto_scrum");
        assert_eq!(list_row(&buffer, alfa), "    ▾ ■ alfa");
        let unavailable = "      ■ beta  [indisponível: pasta não encontrada]";
        assert_eq!(
            list_row(&buffer, beta),
            format!("{}…", unavailable.chars().take(37).collect::<String>()),
            "cut at the 38 columns inside the border"
        );
        // The column of the list (x) where `needle` starts on the row `y`: every char of these
        // rows takes one column.
        let column = |y: u16, needle: &str| -> u16 {
            let row = list_row(&buffer, y);
            let byte = row
                .find(needle)
                .unwrap_or_else(|| panic!("{needle:?} in {row:?}"));
            1 + u16::try_from(row[..byte].chars().count()).unwrap()
        };
        let cell = |x: u16, y: u16| &buffer[(x, y)];
        let bold = |x: u16, y: u16| cell(x, y).modifier.contains(Modifier::BOLD);
        let dim = |x: u16, y: u16| cell(x, y).modifier.contains(Modifier::DIM);
        for (y, icon, name) in [
            (module, MODULE_ICON, "auto_scrum"),
            (alfa, PROJECT_ICON, "alfa"),
            (beta, PROJECT_ICON, "beta"),
        ] {
            let x = column(y, icon);
            assert_eq!(cell(x, y).symbol(), icon);
            assert!(!bold(x, y), "{name}: the icon is not bold");
            assert!(!bold(x + 1, y), "{name}: nor the blank after it");
            assert_eq!(cell(x, y).fg, Color::Reset, "{name}: no new color");
            assert!(!bold(x - 2, y), "{name}: nor the arrow");
            let start = column(y, name);
            assert_eq!(start, x + 2, "{name}: right after the icon and a blank");
            for x in start..start + u16::try_from(name.len()).unwrap() {
                assert!(bold(x, y), "{name}: bold at {x}");
            }
        }
        // The unavailable project: its name bold and dimmed, the icon and the mark only dimmed.
        let name = column(beta, "beta");
        for x in name..name + 4 {
            assert!(dim(x, beta), "beta: dimmed at {x}");
        }
        assert!(
            dim(column(beta, PROJECT_ICON), beta),
            "the icon of beta: dimmed"
        );
        let mark = column(beta, "[indisponível");
        for x in mark..LIST_WIDTH - 1 {
            assert!(!bold(x, beta), "the mark is not bold at {x}");
            assert!(dim(x, beta), "the mark is dimmed at {x}");
        }
        // The available ones are not dimmed.
        assert!(!dim(column(alfa, "alfa"), alfa));
        assert!(!dim(column(module, "auto_scrum"), module));
    }

    #[test]
    fn control_characters_in_the_tree_and_in_the_panel_are_shown_as_question_marks() {
        let (mut f, root) = with_tree();
        let db = Db::open(&root.join("nick.db")).unwrap();
        let id = match tnode(&f.app, "NS-2") {
            NodeId::Ticket(id) => id,
            _ => unreachable!(),
        };
        db.connection()
            .execute("UPDATE tickets SET title = 'a\x1b[2Jb' WHERE id = ?1", [id])
            .unwrap();
        f.app.refresh_tree();
        f.app.select(NodeId::Ticket(id));
        f.app.refresh_tree();
        let buffer = render_at(&f.app, 140, 30, None);
        assert_has(&buffer, "NS-2  [✓ Concluído]  a?[2Jb");
        assert_has(&buffer, "NS-2  a?[2Jb");
        assert!(!text(&buffer).contains('\x1b'));
    }

    #[test]
    fn the_panel_of_a_project_and_of_an_agent_not_live() {
        let (mut f, root) = with_tree();
        let alfa = f.app.rows[0].project.id;
        f.app.select(NodeId::Project(alfa));
        let buffer = render_at(&f.app, 140, 30, None);
        assert_has(&buffer, " Projeto alfa ");
        assert_has(
            &buffer,
            &format!("Caminho: {}", root.join("alfa").display()),
        );
        assert_has(&buffer, "Situação: disponível");
        assert_has(&buffer, "Tickets: 4 (1 ocultos)");
        let beta = f.app.rows[1].project.id;
        f.app.select(NodeId::Project(beta));
        let buffer = render_at(&f.app, 140, 30, None);
        assert_has(&buffer, " Projeto beta ");
        assert_has(&buffer, "Situação: [indisponível: pasta não encontrada]");
        assert_has(&buffer, "Tickets: 0");
        assert_has(
            &buffer,
            "Nenhum ticket neste projeto. Pressione a para criar.",
        );
        // A stopped agent and one active in another nick (NS-39: the actions of each state).
        let agents = f
            .app
            .owner_agents
            .values()
            .flatten()
            .cloned()
            .collect::<Vec<_>>();
        f.app.select(NodeId::Agent(agents[0].id));
        let buffer = render_at(&f.app, 140, 30, None);
        assert_has(&buffer, " Agente ");
        assert_has(&buffer, "Nome: alfa · Dev · NS-1");
        assert_has(&buffer, "Etapa: Dev");
        // NS-70: the engine, of every agent.
        assert_has(&buffer, "Motor: Claude");
        assert_has(&buffer, "Estado: parado");
        assert_has(&buffer, "Aberto em: 2026-11-19 21:46 UTC");
        assert_has(&buffer, "Sessão: s-1");
        assert_has(&buffer, "r retomar esta conversa · o arquivar");
        assert!(
            !text(&buffer).contains("Retomar um agente"),
            "{}",
            text(&buffer)
        );
        assert!(
            !text(&buffer).contains("ID na abertura"),
            "the same ID: no line"
        );
        assert_eq!(
            help_text(&f.app),
            "↑/↓ mover · r retomar · o arquivar · Delete apagar · ← subir · u uso · f mostrar ocultos · \
             d esconder concluídos · v agentes \
             ativos · q sair"
        );
        f.app.select(NodeId::Agent(agents[1].id));
        let buffer = render_at(&f.app, 140, 30, None);
        assert_has(&buffer, "Estado: ativo em outro nick");
        assert_has(
            &buffer,
            "Ativo em outro nick: feche-o lá para retomar aqui.",
        );
        assert_eq!(
            help_text(&f.app),
            "↑/↓ mover · ← subir · u uso · f mostrar ocultos · d esconder concluídos · \
             v agentes ativos · q sair"
        );
    }

    /// The panel of a ticket: the ticket screen of the NS-36 without its agents (on the tree).
    #[test]
    fn the_panel_of_a_ticket_shows_the_stage_the_artifacts_and_the_history() {
        let (mut f, _) = with_tree();
        f.app.select(tnode(&f.app, "NS-1"));
        f.app.refresh_tree();
        let buffer = render_at(&f.app, 140, 30, None);
        assert_has(&buffer, " Ticket NS-1 ");
        assert_has(&buffer, "NS-1  Um");
        assert_has(&buffer, "Etapa atual: Tech Leader");
        assert_has(&buffer, "Plano (não existe):  .nick/docs/NS-1/plan.md");
        assert_has(
            &buffer,
            &format!("Review (não existe):  {}", docs::review_path("NS-1")),
        );
        assert_has(&buffer, "Histórico de etapas");
        // NS-45: with no change, the stage it started in is the current one.
        assert_has(&buffer, "Nenhuma mudança: o ticket começou em Tech Leader.");
        assert!(find(&buffer, "Agentes do ticket").is_none(), "on the tree");
        assert_eq!(
            help_text(&f.app),
            "↑/↓ mover · →/Enter abrir · ← fechar/subir · e editar título · \
             o ocultar/restaurar · g abrir agente · m etapa · i ID · p épico · \
             s suíte · b devolver · u uso · f mostrar ocultos · d esconder concluídos · v agentes ativos · q sair"
        );
        // A history, oldest first, with the date as AAAA-MM-DD HH:MM UTC (raw when odd).
        let detail = f.app.ticket_detail.as_mut().unwrap();
        detail.changes = vec![
            change("po", "tech_leader", "2026-11-19T21:46:05Z"),
            change("tech_leader", "development", "ontem"),
        ];
        let buffer = render_at(&f.app, 140, 30, None);
        let (first, _) = find(
            &buffer,
            "2026-11-19 21:46 UTC  PO → Tech Leader  (operador)",
        )
        .unwrap();
        let (second, _) = find(&buffer, "ontem  Tech Leader → Dev  (operador)").unwrap();
        assert!(first < second);
        // Done, hidden and provisional, with the marks of the list.
        let mut t = staged(1, "abcd1234", "Fim", "done", true);
        t.is_provisional = true;
        f.app.ticket_detail.as_mut().unwrap().ticket = t;
        let buffer = render_at(&f.app, 140, 30, None);
        assert_has(&buffer, "abcd1234  Fim  [provisório]  [oculto]");
        assert_has(&buffer, "Etapa atual: [✓ Concluído]");
        let (y, x) = find(&buffer, "Etapa atual: [✓ Concluído]").unwrap();
        assert_eq!(buffer[(x + 14, y)].fg, Color::Green);
    }

    #[test]
    fn a_long_history_in_the_panel_shows_the_newest_and_how_many_are_older() {
        let (mut f, _) = with_tree();
        f.app.select(tnode(&f.app, "NS-1"));
        f.app.refresh_tree();
        f.app.ticket_detail.as_mut().unwrap().changes = (0..40)
            .map(|i| {
                let (from, to) = if i % 2 == 0 {
                    ("po", "review")
                } else {
                    ("review", "po")
                };
                change(from, to, &format!("2026-11-19T10:{i:02}:00Z"))
            })
            .collect();
        let buffer = render(&f.app);
        assert_has(&buffer, "2026-11-19 10:39 UTC  Review → PO");
        assert!(
            find(&buffer, "2026-11-19 10:00 UTC").is_none(),
            "the oldest go"
        );
        let shown = text(&buffer).matches("2026-11-19 10:").count();
        assert_has(&buffer, &format!("(+{} mudanças mais antigas)", 40 - shown));
        let (cut, _) = find(&buffer, "mudanças mais antigas").unwrap();
        let (newest, _) = find(&buffer, "10:39").unwrap();
        assert!(cut < newest, "the count on top of the section");
        // With the whole height of the panel (no section of agents below it).
        assert!(shown >= 15, "{shown}");
    }

    /// Replaces `without_an_agent_the_border_of_the_list_is_as_before` (NS-37) and
    /// `without_an_agent_there_is_no_panel` (NS-33/34): decision 1 of NS-38, always side by
    /// side; without an agent the focus is on the tree.
    #[test]
    fn without_an_agent_the_tree_is_on_the_left_focused_and_the_panel_on_the_right() {
        let (mut f, _) = with_tree();
        for screen in [Screen::Tree, Screen::Settings] {
            f.app.screen = screen;
            let areas = layout(&f.app, Rect::new(0, 0, 100, 30));
            // Above the status and the help (the help of the module takes two rows here).
            let body = 30 - 1 - areas.help.height;
            assert_eq!(areas.list, Rect::new(0, 0, 40, body), "{screen:?}");
            assert_eq!(areas.panel, Rect::new(40, 0, 60, body), "{screen:?}");
            let buffer = render(&f.app);
            assert_border(&buffer, (0, 0), true, "┏");
            assert_border(&buffer, (39, 10), true, "┃");
            assert_border(&buffer, (40, 0), false, "┌");
            assert_border(&buffer, (99, 10), false, "│");
        }
        // Narrow: at most half the window.
        assert_eq!(layout(&f.app, Rect::new(0, 0, 60, 30)).list.width, 30);
    }

    #[test]
    fn the_live_agents_on_the_tree_and_the_mark_that_goes_up() {
        let (mut f, _) = with_running(&["proj", "fora"]);
        f.app.focus = Focus::List;
        let buffer = render_at(&f.app, 140, 30, None);
        assert_has(&buffer, "Dev  ● vivo");
        assert_has(&buffer, "[FORA DA JAIL]");
        let (y, x) = find(&buffer, "[FORA DA JAIL]").unwrap();
        assert_eq!(buffer[(x + 1, y)].fg, Color::Red);
        let (y, x) = find(&buffer, "● vivo").unwrap();
        assert!(
            !buffer[(x, y)].modifier.contains(Modifier::DIM),
            "live: not dimmed"
        );
        // The first one marked: on its row; and on its closed ancestors.
        f.app.agents[0].unseen = true;
        f.app.relayout();
        assert_has(&render_at(&f.app, 140, 30, None), "Dev  ● saída nova");
        let proj = NodeId::Project(f.app.agents[0].project_id);
        f.app.tree.close(proj);
        f.app.relayout();
        let buffer = render_at(&f.app, 140, 30, None);
        let row = text(&buffer)
            .lines()
            .find(|line| line.contains("▸ ■ proj"))
            .unwrap()
            .to_string();
        assert!(row.contains("▸ ■ proj  ● saída nova"), "{row}");
        assert_eq!(
            help_text(&f.app).rsplit(" · ").nth(1).unwrap(),
            "v agentes ativos (2, 1 com saída nova)"
        );
    }

    #[test]
    fn the_help_of_each_node_with_the_filters_and_the_count() {
        let (mut f, _) = with_running(&["proj"]);
        f.app.focus = Focus::List;
        let live = f.app.selected;
        assert!(matches!(live, NodeId::Agent(_)));
        // NS-57, D9: the agent of `proj` runs in the jail, so the help has `l liberar jail`.
        assert_eq!(
            help_text(&f.app),
            "↑/↓ mover · Enter ir ao terminal · ← subir · x encerrar · l liberar jail · \
             Delete apagar · Ctrl+\\ alternar · u uso · f mostrar ocultos · d esconder concluídos · \
             v agentes ativos (1) · q sair"
        );
        f.app.tree.show_hidden = true;
        f.app.tree.only_active = true;
        assert!(
            help_text(&f.app).ends_with(
                "f esconder ocultos · d esconder concluídos · v mostrar tudo (1) · q sair"
            )
        );
        let project = NodeId::Project(f.app.agents[0].project_id);
        f.app.select(project);
        // NS-94, D14: a project never cleaned has the alert on the `i`.
        assert_eq!(
            help_text(&f.app),
            "↑/↓ mover · →/Enter abrir · ← fechar/subir · a novo ticket · n novo épico · \
             r remover · c configuração · l leitura na jail · i instruções (limpeza pendente) · u uso · f esconder ocultos · d esconder concluídos · v mostrar tudo (1) · q sair"
        );
        f.app.screen = Screen::Settings;
        assert_eq!(
            help_text(&f.app),
            "t trocar atalho · p atalho padrão · c Claude · x Codex · m preferido · a auto · Esc voltar · q sair"
        );
        // With the focus on the terminal: the way back, the new line (NS-49) and the
        // Shift+clique (NS-56).
        f.app.screen = Screen::Tree;
        f.app.select(live);
        f.app.focus = Focus::Terminal;
        assert_eq!(
            help_text(&f.app),
            "Ctrl+\\ voltar à lista · Alt+Enter nova linha · Shift+clique: copiar/colar"
        );
    }

    /// NS-49: with the focus on the terminal, the help shows the Alt+Enter, the new line that
    /// works on any terminal; with another shortcut only the shortcut changes.
    #[test]
    fn the_terminal_help_shows_alt_enter_for_a_new_line() {
        let (mut f, _) = with_running(&["proj"]);
        f.app.focus = Focus::Terminal;
        assert!(f.app.on_terminal());
        assert_eq!(
            help_text(&f.app),
            "Ctrl+\\ voltar à lista · Alt+Enter nova linha · Shift+clique: copiar/colar"
        );
        f.app.shortcut = Shortcut::from_db("ctrl+]").unwrap();
        assert_eq!(
            help_text(&f.app),
            "Ctrl+] voltar à lista · Alt+Enter nova linha · Shift+clique: copiar/colar"
        );
    }

    /// The rows kept from one frame to the next are the ones of the width, of the count and of the
    /// shortcut of now.
    #[test]
    fn the_reserved_help_rows_follow_the_width_and_the_count() {
        let (mut f, _) = with_running(&["proj"]);
        let app = &mut f.app;
        keep_help_rows(app, 100);
        let kept = app.help_reserve;
        assert_eq!(
            kept,
            Some(((100, 1, app.shortcut()), longest_help(app, 100, 1)))
        );
        for _ in 0..2 {
            render_at(app, 100, 30, None);
            render_at(app, 40, 30, None);
            assert_eq!(app.help_reserve, kept, "the drawing only reads");
        }
        let app = &f.app;
        for (width, running) in [(100, 1), (40, 1), (40, 1), (40, 123), (100, 123), (100, 1)] {
            assert_eq!(
                help_rows(app, width, running, 1),
                longest_help(app, width, running),
                "{width} {running}"
            );
        }
        assert!(help_rows(app, 40, 1, 1) > help_rows(app, 100, 1, 1));
        assert_eq!(help_rows(app, 100, 1, 50), 50);
        keep_help_rows(&mut f.app, 40);
        assert_eq!(f.app.help_reserve.map(|((width, ..), _)| width), Some(40));
    }

    /// NS-49: the longer help of the terminal still fits the rows `help_rows` keeps, so the
    /// toggle of the focus resizes no PTY (NS-34).
    #[test]
    fn the_terminal_help_keeps_the_reserved_help_rows() {
        let (mut f, _) = with_running(&["proj"]);
        for width in [100, 60] {
            let area = Rect::new(0, 0, width, 30);
            f.app.focus = Focus::List;
            let list = layout(&f.app, area);
            f.app.focus = Focus::Terminal;
            assert!(f.app.on_terminal());
            let terminal = layout(&f.app, area);
            assert_eq!(list.help.height, terminal.help.height, "{width}");
            assert_eq!(list.terminal, terminal.terminal, "{width}");
        }
    }

    /// NS-56, D2: the help of the terminal fits the width by dropping whole items from the end
    /// (the way back, then the Alt+Enter, then the Shift+clique stay, in that order); when not
    /// even the first fits, it is cut with `…`. Each boundary is exact: it fits with N columns,
    /// not with N-1.
    #[test]
    fn the_terminal_help_drops_items_from_the_end_to_fit() {
        let items = terminal_help_items("Ctrl+\\");
        let all = "Ctrl+\\ voltar à lista · Alt+Enter nova linha · Shift+clique: copiar/colar";
        let two = "Ctrl+\\ voltar à lista · Alt+Enter nova linha";
        let one = "Ctrl+\\ voltar à lista";
        assert_eq!(
            [all, two, one].map(|text| Span::raw(text).width()),
            [73, 44, 21]
        );
        assert_eq!(terminal_help_line(&items, 200), all);
        assert_eq!(terminal_help_line(&items, 73), all);
        assert_eq!(terminal_help_line(&items, 72), two);
        assert_eq!(terminal_help_line(&items, 44), two);
        assert_eq!(terminal_help_line(&items, 43), one);
        assert_eq!(terminal_help_line(&items, 21), one);
        let cut = terminal_help_line(&items, 20);
        assert_eq!(cut, "Ctrl+\\ voltar à lis…");
        assert_eq!(Span::raw(cut.as_str()).width(), 20);
        assert_eq!(terminal_help_line(&items, 1), "…");
        assert_eq!(terminal_help_line(&items, 0), "");
        // Another shortcut of the same size: the same boundaries, with its label.
        let items = terminal_help_items("Ctrl+]");
        assert_eq!(
            terminal_help_line(&items, 73),
            "Ctrl+] voltar à lista · Alt+Enter nova linha · Shift+clique: copiar/colar"
        );
        assert_eq!(
            terminal_help_line(&items, 72),
            "Ctrl+] voltar à lista · Alt+Enter nova linha"
        );
        // A longer label (12 columns more) moves every boundary: the count uses the label.
        let label = Shortcut::from_db("ctrl+alt+shift+f12").unwrap().label();
        assert_eq!(label, "Ctrl+Alt+Shift+F12");
        let items = terminal_help_items(&label);
        let all = "Ctrl+Alt+Shift+F12 voltar à lista · Alt+Enter nova linha · \
                   Shift+clique: copiar/colar";
        assert_eq!(terminal_help_line(&items, 85), all);
        assert_eq!(
            terminal_help_line(&items, 84),
            "Ctrl+Alt+Shift+F12 voltar à lista · Alt+Enter nova linha"
        );
        assert_eq!(
            terminal_help_line(&items, 56),
            "Ctrl+Alt+Shift+F12 voltar à lista · Alt+Enter nova linha"
        );
        assert_eq!(
            terminal_help_line(&items, 55),
            "Ctrl+Alt+Shift+F12 voltar à lista"
        );
        assert_eq!(
            terminal_help_line(&items, 33),
            "Ctrl+Alt+Shift+F12 voltar à lista"
        );
        assert_eq!(
            terminal_help_line(&items, 32),
            "Ctrl+Alt+Shift+F12 voltar à lis…"
        );
    }

    /// NS-56, D2 and D3: on the screen, the help of the terminal is one line fitted to the
    /// width (the rows below it stay empty), and toggling the focus keeps the rows of the help
    /// and the size of the terminal (NS-34) at narrow widths too.
    #[test]
    fn the_terminal_help_never_wraps_and_keeps_the_reserved_rows() {
        let (mut f, _) = with_running(&["proj"]);
        for width in [100, 72, 60, 43, 30] {
            let area = Rect::new(0, 0, width, 30);
            f.app.focus = Focus::List;
            let list = layout(&f.app, area);
            f.app.focus = Focus::Terminal;
            assert!(f.app.on_terminal());
            let terminal = layout(&f.app, area);
            assert_eq!(list.help.height, terminal.help.height, "{width}");
            assert_eq!(list.terminal, terminal.terminal, "{width}");
            let expected = terminal_help_line(&terminal_help_items("Ctrl+\\"), width);
            let screen = text(&render_at(&f.app, width, 30, None));
            let rows: Vec<&str> = screen
                .lines()
                .skip(usize::from(terminal.help.y))
                .take(usize::from(terminal.help.height))
                .map(str::trim_end)
                .collect();
            assert_eq!(rows[0], expected, "{width}");
            assert!(
                rows[1..].iter().all(|row| row.is_empty()),
                "{width}: {rows:?}"
            );
            let first = rows[0];
            match width {
                100 => assert!(first.ends_with("Shift+clique: copiar/colar"), "{first}"),
                60 => assert!(
                    !first.contains("Shift") && !first.contains("copiar"),
                    "{first}"
                ),
                30 => assert!(!first.contains("Alt+Enter"), "{first}"),
                _ => {}
            }
        }
    }

    /// NS-56, D3: at a narrow width (the help of the terminal in one row, cut), the panel of a
    /// new agent is the one `layout` gives it once it is open with the focus on its terminal.
    #[test]
    fn a_new_agent_gets_its_panel_at_a_narrow_width() {
        for width in [43, 30] {
            let (mut f, root) = with_running(&[]);
            let area = Rect::new(0, 0, width, 30);
            let panel = new_agent_panel(&f.app, area);
            let db = Db::open(&root.join("nick.db")).unwrap();
            let dir = root.join("proj");
            std::fs::create_dir_all(&dir).unwrap();
            let p = db
                .insert_project("auto_scrum", "proj", dir.to_str().unwrap())
                .unwrap();
            let t = db.insert_ticket(p.id, "NS-1", false, "t", None).unwrap();
            f.app.refresh_tree();
            f.app.open_agent(
                &dir,
                &(&t).into(),
                crate::app::Opening::Prompt {
                    variant: &Default::default(),
                    suggestion: None,
                    kind: StageType::Development,
                    engine: crate::agents::Engine::Claude,
                    log: Path::new("/log.md"),
                    checks: None,
                },
                precheck(true),
                &mut NoSpawn::default(),
            );
            assert!(f.app.on_terminal(), "{width}");
            // `new_agent_panel` counts the state without a status message; the message of the
            // stage that advanced wraps at these widths and is not the subject here.
            f.app.status = None;
            assert_eq!(layout(&f.app, area).panel, panel, "{width}");
        }
    }

    /// Every place of the help is in `HELP_STATES`, with both filters (the rows of the help
    /// with an agent running never change between them; review NS-34, P1).
    #[test]
    fn every_help_state_is_in_help_states() {
        for place in [
            Place::Module,
            Place::Project,
            Place::Epic,
            Place::Ticket,
            Place::LiveAgent,
            Place::LiveAgentInJail,
            Place::LiveAgentReleased,
            Place::StoppedAgent,
            Place::StoppedAgentInJail,
            Place::ArchivedAgent,
            Place::ElsewhereAgent,
            Place::ReviewChecksRunning,
            Place::ReviewChecksWaiting,
            Place::ReviewChecksInterrupted,
            Place::LiveAgentChecksRunning,
            Place::LiveAgentChecksWaiting,
            Place::StoppedAgentChecksRunning,
            Place::StoppedAgentChecksWaiting,
            Place::LiveAgentChecksInterrupted,
            Place::StoppedAgentChecksInterrupted,
            Place::Settings,
        ] {
            // Exhaustive: a new place does not compile here until it is listed above.
            match place {
                Place::Module
                | Place::Project
                | Place::Epic
                | Place::Ticket
                | Place::LiveAgent
                | Place::LiveAgentInJail
                | Place::LiveAgentReleased
                | Place::StoppedAgent
                | Place::StoppedAgentInJail
                | Place::ArchivedAgent
                | Place::ElsewhereAgent
                | Place::ReviewChecksRunning
                | Place::ReviewChecksWaiting
                | Place::ReviewChecksInterrupted
                | Place::LiveAgentChecksRunning
                | Place::LiveAgentChecksWaiting
                | Place::StoppedAgentChecksRunning
                | Place::StoppedAgentChecksWaiting
                | Place::LiveAgentChecksInterrupted
                | Place::StoppedAgentChecksInterrupted
                | Place::Settings => {}
            }
            let filters: &[(bool, bool)] = if place == Place::Settings {
                &[(false, false)]
            } else {
                &[(false, false), (true, false), (false, true), (true, true)]
            };
            for &(hidden, active) in filters {
                assert!(
                    HELP_STATES.contains(&(place, hidden, false, active)),
                    "{place:?} {hidden} {active}"
                );
            }
        }
    }

    /// NS-68, D9: `Delete apagar` is in the help of every agent it works on, after its last
    /// action, and not in the one of an agent active in another nick (refused, D1).
    #[test]
    fn the_help_has_delete_on_the_agents_it_works_on() {
        let f = fixture();
        let shortcut = f.app.shortcut().label();
        let keys = |place| {
            help_text_for(
                &f.app,
                (place, false, false, false),
                false,
                None,
                None,
                Marks::default(),
            )
            .split(" · f ")
            .next()
            .unwrap()
            .to_string()
        };
        for (place, expected) in [
            (
                Place::LiveAgent,
                format!(
                    "↑/↓ mover · Enter ir ao terminal · ← subir · x encerrar · Delete apagar · \
                     {shortcut} alternar"
                ),
            ),
            (
                Place::LiveAgentInJail,
                format!(
                    "↑/↓ mover · Enter ir ao terminal · ← subir · x encerrar · l liberar jail · \
                     Delete apagar · {shortcut} alternar"
                ),
            ),
            (
                Place::LiveAgentReleased,
                format!(
                    "↑/↓ mover · Enter ir ao terminal · ← subir · x encerrar · l prender na \
                     jail · Delete apagar · {shortcut} alternar"
                ),
            ),
            (
                Place::StoppedAgent,
                "↑/↓ mover · r retomar · o arquivar · Delete apagar · ← subir".to_string(),
            ),
            (
                Place::StoppedAgentInJail,
                "↑/↓ mover · r retomar · o arquivar · l liberar jail · Delete apagar · ← subir"
                    .to_string(),
            ),
            (
                Place::ArchivedAgent,
                "↑/↓ mover · o desarquivar · Delete apagar · ← subir".to_string(),
            ),
            (Place::ElsewhereAgent, "↑/↓ mover · ← subir".to_string()),
        ] {
            assert_eq!(keys(place), format!("{expected} · u uso"), "{place:?}");
        }
    }

    /// NS-57, D9: `l` is in the help only where it works: a live agent of a project with the jail
    /// (to release it, or to jail it again), a stopped one whose project the last check said has
    /// the jail on.
    #[test]
    fn the_help_has_l_only_where_it_works() {
        let (mut f, root) = with_running(&["proj"]);
        f.app.focus = Focus::List;
        let keys = |f: &Fixture| help_text(&f.app).split(" · f ").next().unwrap().to_string();
        assert_eq!(
            keys(&f),
            "↑/↓ mover · Enter ir ao terminal · ← subir · x encerrar · l liberar jail · \
             Delete apagar · Ctrl+\\ alternar · u uso"
        );
        f.app.agents[0].jail = false;
        assert_eq!(
            keys(&f),
            "↑/↓ mover · Enter ir ao terminal · ← subir · x encerrar · l prender na jail · \
             Delete apagar · Ctrl+\\ alternar · u uso"
        );
        f.app.agents[0].project_jail = false;
        assert_eq!(
            keys(&f),
            "↑/↓ mover · Enter ir ao terminal · ← subir · x encerrar · Delete apagar · \
             Ctrl+\\ alternar · u uso",
            "the help of before"
        );
        // A stopped agent of the same project.
        let db = Db::open(&root.join("nick.db")).unwrap();
        let Owner::Ticket(ticket) = f.app.agents[0].owner else {
            panic!("a ticket agent")
        };
        let ended = db
            .insert_agent(
                Owner::Ticket(ticket),
                "po",
                "claude",
                "s-x",
                "proj · PO · NS-1",
                "NS-1",
                None,
            )
            .unwrap();
        db.stop_agent(ended.id).unwrap();
        f.app.refresh_tree();
        f.app.select(NodeId::Agent(ended.id));
        for (jail, expected) in [
            (
                None,
                "↑/↓ mover · r retomar · o arquivar · Delete apagar · ← subir",
            ),
            (
                Some(false),
                "↑/↓ mover · r retomar · o arquivar · Delete apagar · ← subir",
            ),
            (
                Some(true),
                "↑/↓ mover · r retomar · o arquivar · l liberar jail · Delete apagar · ← subir",
            ),
        ] {
            f.app.rows[0].jail = jail;
            assert_eq!(keys(&f), format!("{expected} · u uso"), "{jail:?}");
            assert_eq!(
                f.app.jail_toggle(ended.id).is_some(),
                expected.contains("l liberar"),
                "the help and the key agree: {jail:?}"
            );
        }
    }

    /// Neither the jail toggle (NS-57) nor Settings (NS-87) may reserve more help rows
    /// than the original tree nodes at any width.
    #[test]
    fn the_longest_help_is_still_the_one_of_before() {
        let f = fixture();
        let before = [
            Place::Module,
            Place::Project,
            Place::Epic,
            Place::Ticket,
            Place::LiveAgent,
            Place::StoppedAgent,
            Place::ArchivedAgent,
            Place::ElsewhereAgent,
        ];
        let count = Some("9, 9 com saída nova".to_string());
        for width in 20..=200 {
            let rows = |all: bool| {
                HELP_STATES
                    .into_iter()
                    .filter(|state| all || before.contains(&state.0))
                    .map(|state| {
                        let text = help_text_for(
                            &f.app,
                            state,
                            false,
                            None,
                            count.clone(),
                            Marks::default(),
                        );
                        wrap_words(&text, width).len()
                    })
                    .max()
                    .unwrap()
            };
            assert_eq!(rows(true), rows(false), "at {width} columns");
        }
    }

    /// Moving the selection between the kinds of node and toggling the filters resizes no
    /// terminal (the plan of NS-38, step 11; review NS-34, P1).
    #[test]
    fn moving_on_the_tree_and_the_filters_resize_no_terminal() {
        let (mut f, root) = with_running(&["proj", "fora"]);
        // An ended agent of `proj`, beside the live one.
        let db = Db::open(&root.join("nick.db")).unwrap();
        let Owner::Ticket(ticket) = f.app.agents[0].owner else {
            panic!("a ticket agent")
        };
        let ended = db
            .insert_agent(
                Owner::Ticket(ticket),
                "po",
                "claude",
                "s-x",
                "proj · PO · NS-1",
                "NS-1",
                None,
            )
            .unwrap();
        db.stop_agent(ended.id).unwrap();
        f.app.refresh_tree();
        let nodes = [
            MODULE,
            NodeId::Project(f.app.agents[0].project_id),
            NodeId::Ticket(ticket),
            NodeId::Agent(f.app.agents[0].id),
            NodeId::Agent(ended.id),
        ];
        for (width, height) in [(100, 30), (120, 40), (50, 30), (140, 40), (80, 24)] {
            let area = Rect::new(0, 0, width, height);
            let mut sizes: Vec<Vec<Rect>> = Vec::new();
            for screen in [Screen::Tree, Screen::Settings] {
                for node in nodes {
                    for (hidden, active, done) in [
                        (false, false, false),
                        (true, false, false),
                        (false, true, false),
                        (true, true, false),
                        // NS-54: the filter of the done ones.
                        (false, false, true),
                        (true, true, true),
                    ] {
                        for focus in [Focus::List, Focus::Terminal] {
                            for unseen in [false, true] {
                                f.app.screen = screen;
                                f.app.select(node);
                                f.app.tree.show_hidden = hidden;
                                f.app.tree.only_active = active;
                                f.app.tree.hide_done = done;
                                f.app.focus = focus;
                                f.app.agents[1].unseen = unseen;
                                f.app.relayout();
                                sizes.push(
                                    f.app
                                        .agents()
                                        .iter()
                                        .map(|agent| agent_area(&f.app, area, agent))
                                        .collect(),
                                );
                            }
                        }
                    }
                }
            }
            assert_eq!(
                sizes.iter().find(|s| **s != sizes[0]),
                None,
                "{width}x{height}: {:?}",
                sizes[0]
            );
        }
    }

    #[test]
    fn a_tiny_terminal_does_not_panic_on_the_tree() {
        let (mut f, _) = with_tree();
        for node in [MODULE, tnode(&f.app, "NS-1")] {
            f.app.select(node);
            f.app.refresh_tree();
            for (w, h) in [(1, 1), (2, 2), (3, 3), (10, 3), (20, 6), (40, 12)] {
                render_at(&f.app, w, h, None);
            }
        }
        let (f, _) = with_running(&["proj"]);
        for (w, h) in [(1, 1), (3, 3), (20, 6)] {
            render_at(&f.app, w, h, None);
        }
    }

    /// A stage the database should never have (the `CHECK` forbids it) shows raw on the tree,
    /// with no panic (NS-36).
    #[test]
    fn an_unknown_stage_shows_raw_on_the_tree() {
        let (spans, _) = ticket_spans(&staged(4, "NS-4", "Quatro", "archived", false));
        let text: String = spans.iter().map(|span| span.content.as_ref()).collect();
        assert_eq!(text, "NS-4  [archived]  Quatro");
    }

    /// Review of the NS-38, P1: the mark of new output shows whole on the row of the agent at
    /// the real width of the tree (28 columns at depth 3), whatever the stage and the jail. A
    /// marked agent is live: the mark takes the place of `● vivo`, before `[FORA DA JAIL]`.
    #[test]
    fn the_mark_of_a_live_agent_fits_in_the_tree_out_of_the_jail() {
        let (mut f, root) = with_running(&["fora"]);
        f.app.focus = Focus::List;
        let db = Db::open(&root.join("nick.db")).unwrap();
        let id = f.app.agents[0].id;
        db.connection()
            .execute(
                "UPDATE agents SET stage = 'tech_leader' WHERE id = ?1",
                [id],
            )
            .unwrap();
        f.app.refresh_tree();
        f.app.agents[0].unseen = true;
        f.app.relayout();
        let buffer = render(&f.app);
        let (y, _) = find(&buffer, "Tech Leader").expect("the row of the agent");
        let row = list_row(&buffer, y);
        assert!(row.contains("Tech Leader  ● saída nova"), "{row:?}");
        assert!(!row.contains("● vivo"), "the mark in its place: {row:?}");
        // Seen, `● vivo` and `[FORA DA JAIL]` again (the end cut at 40 columns).
        f.app.agents[0].unseen = false;
        let row = list_row(&render(&f.app), y);
        assert!(row.contains("Tech Leader  ● vivo  [FORA"), "{row:?}");
    }

    // ---- NS-39: the stopped and the archived agents ----

    /// The agents of NS-1 of `with_tree`: the stopped Dev and the PO active in another nick.
    fn ns1_agents(f: &Fixture) -> Vec<Agent> {
        let mut agents: Vec<Agent> = f.app.owner_agents.values().flatten().cloned().collect();
        agents.sort_by_key(|a| a.id);
        agents
    }

    #[test]
    fn an_archived_agent_is_dimmed_marked_and_only_with_the_filter() {
        let (mut f, root) = with_tree();
        let db = Db::open(&root.join("nick.db")).unwrap();
        let dev = ns1_agents(&f)[0].id;
        db.archive_agent(dev).unwrap();
        f.app.refresh_tree();
        let buffer = render_at(&f.app, 140, 30, None);
        assert!(
            find(&buffer, "Dev  arquivado").is_none(),
            "out of the tree without f"
        );
        f.app.tree.show_hidden = true;
        f.app.refresh_tree();
        let buffer = render_at(&f.app, 140, 30, None);
        let (y, x) = find(&buffer, "Dev  [arquivado]  Claude  2")
            .unwrap_or_else(|| panic!("{}", text(&buffer)));
        assert!(buffer[(x, y)].modifier.contains(Modifier::DIM), "dimmed");
        // Its panel and its help: only the way back.
        f.app.select(NodeId::Agent(dev));
        let buffer = render_at(&f.app, 140, 30, None);
        assert_has(&buffer, "Estado: arquivado");
        assert_has(&buffer, "o desarquivar");
        assert!(!text(&buffer).contains("r retomar"), "{}", text(&buffer));
        assert_eq!(
            help_text(&f.app),
            "↑/↓ mover · o desarquivar · Delete apagar · ← subir · u uso · f esconder ocultos · \
             d esconder concluídos · v agentes ativos · q sair"
        );
    }

    #[test]
    fn a_live_agent_and_a_stopped_one_are_told_apart() {
        let (mut f, root) = with_running(&["proj"]);
        let db = Db::open(&root.join("nick.db")).unwrap();
        let Owner::Ticket(ticket) = f.app.agents[0].owner else {
            panic!("a ticket agent")
        };
        let stopped = db
            .insert_agent(
                Owner::Ticket(ticket),
                "po",
                "claude",
                "s-x",
                "proj · PO · NS-1",
                "NS-1",
                None,
            )
            .unwrap();
        db.stop_agent(stopped.id).unwrap();
        f.app.refresh_tree();
        let buffer = render_at(&f.app, 140, 30, None);
        let at = |needle| find(&buffer, needle).unwrap_or_else(|| panic!("{needle}"));
        let dim = |(y, x): (u16, u16)| buffer[(x, y)].modifier.contains(Modifier::DIM);
        assert!(!dim(at("● vivo")), "live: not dimmed");
        assert!(dim(at("PO  parado")), "stopped: dimmed");
    }

    #[test]
    fn the_panel_says_the_id_at_the_opening_when_it_is_not_the_id_of_now() {
        let (mut f, root) = with_tree();
        let db = Db::open(&root.join("nick.db")).unwrap();
        let dev = ns1_agents(&f)[0].id;
        db.connection()
            .execute("UPDATE agents SET opened_key = 'NS-0' WHERE id = ?1", [dev])
            .unwrap();
        f.app.refresh_tree();
        f.app.select(NodeId::Agent(dev));
        assert_has(&render_at(&f.app, 140, 30, None), "ID na abertura: NS-0");
        // Before the NS-39 (NULL): from the name, the same ID, no line.
        db.connection()
            .execute("UPDATE agents SET opened_key = NULL WHERE id = ?1", [dev])
            .unwrap();
        f.app.refresh_tree();
        assert!(!text(&render_at(&f.app, 140, 30, None)).contains("ID na abertura"));
        // A name that does not give it: unknown.
        db.connection()
            .execute("UPDATE agents SET name = 'sem id' WHERE id = ?1", [dev])
            .unwrap();
        f.app.refresh_tree();
        assert_has(
            &render_at(&f.app, 140, 30, None),
            "ID na abertura: desconhecido",
        );
    }

    /// NS-50: the panel shows the effective session and, when the resume follows another one, the
    /// session of the opening (the key of the lock) too.
    #[test]
    fn the_panel_shows_the_effective_session_and_the_one_of_the_opening() {
        let (mut f, root) = with_tree();
        let db = Db::open(&root.join("nick.db")).unwrap();
        let dev = ns1_agents(&f)[0].id;
        f.app.select(NodeId::Agent(dev));
        let buffer = render_at(&f.app, 140, 30, None);
        assert_has(&buffer, "Sessão: s-1");
        assert!(
            !text(&buffer).contains("Sessão na abertura"),
            "no swap: no line"
        );
        db.connection()
            .execute(
                "UPDATE agents SET resume_session_id = 's-b' WHERE id = ?1",
                [dev],
            )
            .unwrap();
        f.app.refresh_tree();
        let buffer = render_at(&f.app, 140, 30, None);
        assert_has(&buffer, "Sessão: s-b");
        assert_has(&buffer, "Sessão na abertura: s-1");
        assert!(!text(&buffer).contains("Sessão: s-1"), "{}", text(&buffer));
        assert_has(&buffer, "r retomar esta conversa · o arquivar");
        // Its control characters do not reach the terminal.
        db.connection()
            .execute(
                "UPDATE agents SET resume_session_id = 's\x1bb' WHERE id = ?1",
                [dev],
            )
            .unwrap();
        f.app.refresh_tree();
        assert_has(&render_at(&f.app, 140, 30, None), "Sessão: s?b");
    }

    #[test]
    fn the_dialogs_of_the_lost_conversation_and_of_archiving() {
        let (mut f, _) = with_tree();
        let agent = ns1_agents(&f)[0].clone();
        let Owner::Ticket(ticket_id) = agent.owner else {
            panic!("a ticket agent")
        };
        let ticket = f.app.ticket(ticket_id).unwrap().clone();
        f.app.dialog = Some(Dialog::ConversationLost {
            project: PathBuf::from("/alfa"),
            agent: agent.clone(),
            holder: (&ticket).into(),
            precheck: Precheck {
                jail: true,
                jira: false,
                sentry: false,
                jira_url: None,
                warning: None,
            },
        });
        let buffer = render(&f.app);
        assert_has(&buffer, " Conversa não encontrada ");
        assert!(
            flat(&buffer).contains(
                "A conversa do agente alfa · Dev · NS-1 não existe mais no claude (o histórico \
                 foi apagado ou o projeto mudou de pasta). Nada foi aberto."
            ),
            "{}",
            text(&buffer)
        );
        assert_eq!(
            last_line(&buffer).trim(),
            "a arquivar · n abrir novo agente nesta etapa · Esc cancelar"
        );
        f.app.dialog = Some(Dialog::ConfirmArchive { agent });
        let buffer = render(&f.app);
        assert_has(&buffer, " Arquivar agente ");
        assert!(
            flat(&buffer).contains(
                "Arquivar o agente alfa · Dev · NS-1? Ele sai da árvore e volta com f. (s/N)"
            ),
            "{}",
            text(&buffer)
        );
        assert_eq!(
            last_line(&buffer).trim(),
            "s arquivar · qualquer outra tecla cancela"
        );
    }

    #[test]
    fn the_lost_codex_conversation_names_its_engine_and_home() {
        let (mut f, _) = with_tree();
        let mut agent = ns1_agents(&f)[0].clone();
        agent.engine = "codex".into();
        let Owner::Ticket(ticket_id) = agent.owner else {
            unreachable!()
        };
        f.app.dialog = Some(Dialog::ConversationLost {
            project: PathBuf::from("/alfa"),
            agent,
            holder: f.app.ticket(ticket_id).unwrap().into(),
            precheck: Precheck {
                jail: false,
                jira: false,
                sentry: false,
                jira_url: None,
                warning: None,
            },
        });
        let text = flat(&render_at(&f.app, 40, 30, None));
        assert!(text.contains("não existe mais no codex"));
        assert!(text.contains("A conversa do codex continua em ~/.codex."));
    }

    /// NS-68, D3: the two questions of deleting an agent, red (no cyan cell), with the title,
    /// the text (the warning of the live one only when live), the name through `printable` and
    /// the keys.
    #[test]
    fn the_two_dialogs_of_deleting_an_agent_are_red_and_say_what_happens() {
        let (mut f, _) = with_tree();
        let mut agent = ns1_agents(&f)[0].clone();
        agent.name = "alfa · Dev\x1b · NS-1".into();
        let first = "Apagar o agente alfa · Dev? · NS-1? Ele sai do nick e não pode ser retomado \
                     por aqui. A conversa do claude continua em ~/.claude.";
        let running = "Ele está rodando e será encerrado.";
        let again = "Tem certeza? Isso não tem volta. (s/N)";
        let next = "s continuar · qualquer outra tecla cancela";
        let delete = "s apagar · qualquer outra tecla cancela";
        for (dialog, expected, live, keys) in [
            (
                Dialog::ConfirmDeleteAgent {
                    agent: agent.clone(),
                    live: false,
                },
                first.to_string(),
                false,
                next,
            ),
            (
                Dialog::ConfirmDeleteAgent {
                    agent: agent.clone(),
                    live: true,
                },
                format!("{first} {running}"),
                true,
                next,
            ),
            (
                Dialog::ConfirmDeleteAgentAgain {
                    agent: agent.clone(),
                    live: true,
                },
                again.to_string(),
                false,
                delete,
            ),
            (
                Dialog::ConfirmDeleteAgentAgain {
                    agent: agent.clone(),
                    live: false,
                },
                again.to_string(),
                false,
                delete,
            ),
        ] {
            let name = format!("{dialog:?}");
            f.app.dialog = Some(dialog);
            let buffer = render(&f.app);
            assert_has(&buffer, " Apagar agente ");
            assert!(
                flat(&buffer).contains(&expected),
                "{name}: {}",
                text(&buffer)
            );
            assert_eq!(
                flat(&buffer).contains(running),
                live,
                "{name}: the warning only when live"
            );
            assert!(!flat(&buffer).contains('\x1b'), "{name}");
            assert_eq!(last_line(&buffer).trim(), keys, "{name}");
            let corners = all_of(&buffer, "┏");
            assert_eq!(corners.len(), 1, "{name}");
            let (x, y) = corners[0];
            assert_border_color(&buffer, (x, y), "┏", Some(IRREVERSIBLE_COLOR));
            assert_border_color(&buffer, (x, y + 1), "┃", Some(IRREVERSIBLE_COLOR));
            assert!(
                buffer.content.iter().all(|cell| cell.fg != FOCUS_COLOR),
                "{name}: no cyan cell"
            );
        }
    }

    /// NS-68, D3: in a narrow terminal (40 columns) the first question wraps by words, and the
    /// warning of a live one is whole.
    #[test]
    fn the_first_question_of_deleting_wraps_in_a_narrow_terminal() {
        let (mut f, _) = with_tree();
        let agent = ns1_agents(&f)[0].clone();
        f.app.dialog = Some(Dialog::ConfirmDeleteAgent { agent, live: true });
        let buffer = render_at(&f.app, 40, 30, None);
        let flat = flat(&buffer);
        for piece in [
            "Apagar o agente alfa · Dev · NS-1?",
            "~/.claude.",
            "Ele está rodando e será encerrado.",
        ] {
            assert!(flat.contains(piece), "{piece}: {}", text(&buffer));
        }
    }

    /// Review of the NS-39, point 6: a state this nick does not know is not shown as stopped,
    /// and its panel and its help offer no action.
    #[test]
    fn an_unknown_state_is_shown_as_unknown_with_no_action() {
        let (mut f, root) = with_tree();
        let db = Db::open(&root.join("nick.db")).unwrap();
        let dev = ns1_agents(&f)[0].id;
        db.connection()
            .execute("UPDATE agents SET state = 'futuro' WHERE id = ?1", [dev])
            .unwrap();
        f.app.refresh_tree();
        f.app.select(NodeId::Agent(dev));
        let buffer = render_at(&f.app, 140, 30, None);
        assert_has(&buffer, "Dev  estado desconhecido");
        assert_has(&buffer, "Estado: desconhecido (futuro)");
        assert_has(
            &buffer,
            "Este nick não conhece o estado deste agente: nada a fazer aqui.",
        );
        assert!(!text(&buffer).contains("r retomar"), "{}", text(&buffer));
        assert_eq!(
            help_text(&f.app),
            "↑/↓ mover · ← subir · u uso · f mostrar ocultos · d esconder concluídos · \
             v agentes ativos · q sair"
        );
    }

    // ---- the epics (NS-40) ----

    /// A project `proj` with the epic EPIC-1 (the ticket NS-1 in it) and the ticket NS-2 without
    /// epic, the epic selected with its branches open. The second connection stores the rows.
    fn with_epic_tree() -> (Fixture, Db, PathBuf) {
        let mut f = fixture();
        let root = std::fs::canonicalize(f._tmp.path()).unwrap();
        let dir = root.join("proj");
        std::fs::create_dir_all(dir.join(".nick")).unwrap();
        std::fs::write(dir.join(".nick/nick.conf"), "").unwrap();
        let db = Db::open(&root.join("nick.db")).unwrap();
        let p = db
            .insert_project("auto_scrum", "proj", dir.to_str().unwrap())
            .unwrap();
        let e = db
            .insert_epic(p.id, "EPIC-1", false, "Plano longo")
            .unwrap();
        let t = db
            .insert_ticket(p.id, "NS-1", false, "Dentro", Some(e.id))
            .unwrap();
        db.insert_ticket(p.id, "NS-2", false, "Fora", None).unwrap();
        f.app.refresh_tree();
        f.app.reveal_and_select(NodeId::Ticket(t.id));
        f.app.refresh_tree();
        f.app.select(NodeId::Epic(e.id));
        f.app.refresh_tree();
        (f, db, dir)
    }

    fn spans_text(spans: &[Span]) -> String {
        spans.iter().map(|span| span.content.as_ref()).collect()
    }

    #[test]
    fn the_label_of_an_epic_has_the_mark_bold_and_dims_when_hidden() {
        let mut epic = Epic {
            id: 1,
            project_id: 1,
            key: "EPIC-1".into(),
            is_provisional: false,
            title: "Plano".into(),
            created_at: String::new(),
            hidden_at: None,
            done_at: None,
        };
        let (spans, style) = epic_spans(&epic);
        // NS-54: the state right after `[épico]` (`[aberto]`, decision of the user).
        assert_eq!(spans_text(&spans), "EPIC-1  [épico]  [aberto]  Plano");
        assert_eq!(spans[2].content, "[épico]");
        assert!(spans[2].style.add_modifier.contains(Modifier::BOLD));
        assert_eq!(spans[2].style.fg, None, "the mark only bold");
        // NS-45: the ID and the title in purple.
        assert_eq!(spans[0].style.fg, Some(EPIC_COLOR));
        assert_eq!(spans[5].style.fg, Some(EPIC_COLOR));
        assert!(!style.add_modifier.contains(Modifier::DIM));
        epic.is_provisional = true;
        epic.hidden_at = Some("x".into());
        let (spans, style) = epic_spans(&epic);
        assert_eq!(
            spans_text(&spans),
            "EPIC-1  [épico]  [aberto]  Plano  [provisório]  [oculto]"
        );
        assert!(style.add_modifier.contains(Modifier::DIM));
        assert_eq!(spans[6].style.fg, None, "[provisório] with no color");
        assert_eq!(spans[7].style.fg, None, "[oculto] with no color");
        epic.title = "\x1b[2J".into();
        assert_eq!(
            spans_text(&epic_spans(&epic).0),
            "EPIC-1  [épico]  [aberto]  ?[2J  [provisório]  [oculto]"
        );
    }

    #[test]
    fn the_tree_shows_the_epic_before_the_tickets_and_a_long_id_fits_with_its_mark() {
        let (f, db, _) = with_epic_tree();
        let buffer = render(&f.app);
        let (epic_row, _) = find(&buffer, "EPIC-1  [épico]").expect("the epic");
        let (inside, _) = find(&buffer, "NS-1  [Aberto]").expect("its ticket");
        let (outside, _) = find(&buffer, "NS-2  [Aberto]").expect("the loose ticket");
        assert!(epic_row < inside && inside < outside, "{}", text(&buffer));
        // The highlight symbol (2), three levels (6) and a leaf (2).
        assert!(
            list_row(&buffer, inside).starts_with("          NS-1"),
            "depth 3: {:?}",
            list_row(&buffer, inside)
        );
        // An ID of 8 characters and the mark fit in the 34 columns of depth 2.
        let p = f.app.project_rows()[0].project.id;
        db.insert_epic(p, "abcd1234", true, "um título bem longo que é cortado")
            .unwrap();
        let mut f = f;
        f.app.refresh_tree();
        let buffer = render(&f.app);
        let (y, _) = find(&buffer, "abcd1234").expect("the long one");
        assert!(
            list_row(&buffer, y).contains("abcd1234  [épico]"),
            "{:?}",
            list_row(&buffer, y)
        );
    }

    /// NS-53: the line `Jira: <link>` of the panel of a ticket, right after its head (or after the
    /// line of its epic) and before the stage; none without a link.
    #[test]
    fn the_panel_of_a_ticket_shows_its_jira_link() {
        let (mut f, _) = with_tree();
        f.app.select(tnode(&f.app, "NS-1"));
        f.app.refresh_tree();
        let without = text(&render_at(&f.app, 140, 30, None));
        assert!(!without.contains("Jira:"), "no link: no line\n{without}");
        f.app.ticket_detail.as_mut().unwrap().jira_link = Some("https://j/browse/NS-1".into());
        let buffer = render_at(&f.app, 140, 30, None);
        let (head, _) = find(&buffer, "NS-1  Um").unwrap();
        let (jira, _) = find(&buffer, "Jira: https://j/browse/NS-1").unwrap();
        let (stage, _) = find(&buffer, "Etapa atual:").unwrap();
        assert_eq!((head + 1, jira + 1), (jira, stage), "{}", text(&buffer));
        // Without the line, the rest of the panel is the one of before, a row up.
        let with = text(&buffer);
        let with: Vec<&str> = with.lines().filter(|l| !l.contains("Jira:")).collect();
        let before: Vec<&str> = without.lines().collect();
        assert_eq!(with[..stage as usize - 1], before[..stage as usize - 1]);
        // A control character of the base shows as "?".
        f.app.ticket_detail.as_mut().unwrap().jira_link = Some("https://j\x1b[2J/NS-1".into());
        let buffer = render_at(&f.app, 140, 30, None);
        assert_has(&buffer, "Jira: https://j?[2J/NS-1");
    }

    #[test]
    fn the_jira_link_of_a_ticket_in_an_epic_comes_after_the_epic() {
        let (mut f, db, _) = with_epic_tree();
        let t = db
            .list_tickets(f.app.project_rows()[0].project.id, true)
            .unwrap()
            .into_iter()
            .find(|t| t.key == "NS-1")
            .unwrap();
        f.app.select(NodeId::Ticket(t.id));
        f.app.refresh_tree();
        f.app.ticket_detail.as_mut().unwrap().jira_link = Some("https://j/browse/NS-1".into());
        let buffer = render(&f.app);
        let (epic, _) = find(&buffer, "Épico: EPIC-1 — Plano longo").unwrap();
        let (jira, _) = find(&buffer, "Jira: https://j/browse/NS-1").unwrap();
        let (stage, _) = find(&buffer, "Etapa atual:").unwrap();
        assert_eq!((epic + 1, jira + 1), (jira, stage), "{}", text(&buffer));
    }

    /// NS-53: the line `Jira: <link>` of the panel of an epic, right after `Pasta:`.
    #[test]
    fn the_panel_of_an_epic_shows_its_jira_link() {
        let (mut f, _, _) = with_epic_tree();
        let without = text(&render(&f.app));
        assert!(!without.contains("Jira:"), "no link: no line\n{without}");
        f.app.epic_detail.as_mut().unwrap().jira_link = Some("https://j/browse/EPIC-1".into());
        let buffer = render(&f.app);
        let (folder, _) = find(&buffer, "Pasta: .nick/docs/EPIC-1/").unwrap();
        let (jira, _) = find(&buffer, "Jira: https://j/browse/EPIC-1").unwrap();
        let (plan, _) = find(&buffer, "Plano (não existe)").unwrap();
        assert_eq!((folder + 1, jira + 1), (jira, plan), "{}", text(&buffer));
        f.app.epic_detail.as_mut().unwrap().jira_link = Some("https://j\x07/EPIC-1".into());
        let buffer = render(&f.app);
        assert_has(&buffer, "Jira: https://j?/EPIC-1");
    }

    #[test]
    fn the_panel_of_an_epic_has_no_stage_history_nor_m() {
        let (mut f, _, dir) = with_epic_tree();
        let buffer = render(&f.app);
        assert_has(&buffer, " Épico EPIC-1 ");
        assert_has(&buffer, "Épico EPIC-1 — Plano longo");
        assert_has(&buffer, "Pasta: .nick/docs/EPIC-1/");
        assert_has(&buffer, "Plano (não existe):  .nick/docs/EPIC-1/plan.md");
        assert_has(&buffer, "Tickets: 1");
        assert_has(&buffer, "Agentes do épico: só PO e Tech Leader.");
        for absent in ["Etapa", "Histórico", "m etapa", "mudar etapa"] {
            assert!(
                find(&buffer, absent).is_none(),
                "{absent}: {}",
                text(&buffer)
            );
        }
        assert_eq!(
            help_text(&f.app),
            "↑/↓ mover · →/Enter abrir · ← fechar/subir · a novo ticket · e editar título · \
             o ocultar/restaurar · c concluir/reabrir · g abrir agente · i editar ID · \
             u uso · f mostrar ocultos · d esconder concluídos · v agentes ativos · q sair"
        );
        // The plan from the disk, and the hidden tickets counted.
        std::fs::create_dir_all(dir.join(".nick/docs/EPIC-1")).unwrap();
        std::fs::write(dir.join(".nick/docs/EPIC-1/plan.md"), "x").unwrap();
        f.app.refresh_tree();
        if let Some(detail) = f.app.epic_detail.as_mut() {
            detail.hidden_tickets = 1;
        }
        let buffer = render(&f.app);
        assert_has(&buffer, "Plano (existe):  .nick/docs/EPIC-1/plan.md");
        assert_has(&buffer, "Tickets: 1 (1 oculto)");
        // The plural (review of the NS-40, P3.2).
        if let Some(detail) = f.app.epic_detail.as_mut() {
            detail.tickets = 3;
            detail.hidden_tickets = 2;
        }
        assert_has(&render(&f.app), "Tickets: 3 (2 ocultos)");
    }

    #[test]
    fn the_panel_of_a_ticket_in_an_epic_says_the_epic() {
        let (mut f, _, _) = with_epic_tree();
        let inside = f
            .app
            .tickets
            .values()
            .flatten()
            .find(|t| t.key == "NS-1")
            .unwrap()
            .id;
        let outside = f
            .app
            .tickets
            .values()
            .flatten()
            .find(|t| t.key == "NS-2")
            .unwrap()
            .id;
        f.app.select(NodeId::Ticket(inside));
        f.app.refresh_tree();
        assert_has(&render(&f.app), "Épico: EPIC-1 — Plano longo");
        f.app.select(NodeId::Ticket(outside));
        f.app.refresh_tree();
        assert!(
            find(&render(&f.app), "Épico:").is_none(),
            "only with an epic"
        );
    }

    #[test]
    fn the_project_help_has_n_and_the_epic_place_is_in_the_help_states() {
        let (mut f, _, _) = with_epic_tree();
        let p = f.app.project_rows()[0].project.id;
        f.app.select(NodeId::Project(p));
        // NS-94, D14: a project never cleaned has the alert on the `i`.
        assert_eq!(
            help_text(&f.app),
            "↑/↓ mover · →/Enter abrir · ← fechar/subir · a novo ticket · n novo épico · \
             r remover · c configuração · l leitura na jail · i instruções (limpeza pendente) · u uso · f mostrar ocultos · d esconder concluídos · v agentes ativos · q sair"
        );
        // NS-57: 89 (the 3 places of the `l`); 65 before.
        assert_eq!(HELP_STATES.len(), 161);
        assert_eq!(
            HELP_STATES
                .iter()
                .filter(|(place, ..)| *place == Place::Epic)
                .count(),
            8
        );
    }

    #[test]
    fn project_reads_and_secret_warning() {
        let (mut f, _, _) = with_epic_tree();
        let source = project(1, "app", "/p/app");
        let other = project(2, "infra", "/p/infra");
        f.app.dialog = Some(Dialog::ProjectReads {
            project: source.clone(),
            choices: vec![
                (other.clone(), true),
                (project(3, "docs", "/p/docs"), false),
            ],
            index: 0,
        });
        let buf = render(&f.app);
        assert_has(&buf, "> [x] infra (/p/infra)");
        assert_has(&buf, "[ ] docs (/p/docs)");
        f.app.dialog = Some(Dialog::ProjectReads {
            project: source.clone(),
            choices: (0..50)
                .map(|id| (project(id, &format!("repo{id}"), "/p"), false))
                .collect(),
            index: 49,
        });
        assert_has(&render(&f.app), "> [ ] repo49");
        f.app.dialog = Some(Dialog::ConfirmProjectRead {
            project: source.clone(),
            other,
        });
        let buf = render(&f.app);
        for s in [
            " Leitura na jail ",
            "*.tfstate",
            "*.tfvars",
            "s ligar · qualquer outra tecla cancela",
        ] {
            assert_has(&buf, s);
        }
    }

    /// NS-92: the dialog "Instruções do projeto": the state, the items marked in text, the last
    /// cleanup, the ticket open and only the buttons of the state; its two confirmations.
    #[test]
    fn the_dialog_of_the_instructions_of_the_project() {
        use crate::instructions::{Item, inspect};
        let (mut f, _, _) = with_epic_tree();
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("siga");
        std::fs::create_dir_all(dir.join(".nick")).unwrap();
        std::fs::write(dir.join("CLAUDE.md"), "regra\n".repeat(11_000)).unwrap();
        let siga = project(1, "siga", dir.to_str().unwrap());
        let view = |open: Option<&str>, focus| InstructionsView {
            project: siga.clone(),
            report: inspect(&dir),
            open_ticket: open.map(str::to_string),
            open_kind: crate::tickets::InstructionKind::Migration,
            last: None,
            alert: None,
            consumption: None,
            focus,
        };
        f.app.dialog = Some(Dialog::ProjectInstructions(Box::new(view(
            None,
            InstructionsButton::CreateMissing,
        ))));
        let buf = render_at(&f.app, 160, 40, None);
        for s in [
            " Instruções do projeto ",
            "Projeto: siga",
            "Migração pendente: Falta o AGENTS.md na raiz do projeto.",
            "✗ AGENTS.md: falta",
            "✗ CLAUDE.md: 64,5 KiB, não é só a linha @AGENTS.md",
            "✗ Carregado em toda sessão (AGENTS.md + CLAUDE.md): 64,5 KiB de 16 KiB",
            "Nenhuma limpeza registrada.",
            "[ Criar o que falta ]   [ Criar ticket de migração ]   [ Fechar ]",
            "←/→/Tab escolher · Enter acionar · Esc fechar",
        ] {
            assert_has(&buf, s);
        }
        // With a ticket of migration open: its ID, and no button to create another.
        f.app.dialog = Some(Dialog::ProjectInstructions(Box::new(view(
            Some("abcd1234"),
            InstructionsButton::Close,
        ))));
        let buf = render_at(&f.app, 160, 40, None);
        assert_has(&buf, "Ticket de migração aberto: abcd1234");
        assert_has(&buf, "[ Criar o que falta ]   [ Fechar ]");
        assert!(!text(&buf).contains("Criar ticket de migração"));
        let report = inspect(&dir);
        f.app.dialog = Some(Dialog::ConfirmAdoptInstructions {
            project: siga.clone(),
            items: vec![Item::History, Item::HistoryLine],
            labels: vec![
                Item::History.label(&report),
                Item::HistoryLine.label(&report),
            ],
        });
        let buf = render_at(&f.app, 160, 40, None);
        for s in [
            "Criar no projeto siga:",
            "- criar .nick/HISTORY.md",
            "- criar .nick/.gitignore com a linha !HISTORY.md",
            "Nenhum arquivo existente é sobrescrito. Criar? (s/N)",
            "s criar · qualquer outra tecla volta",
        ] {
            assert_has(&buf, s);
        }
        f.app.dialog = Some(Dialog::ConfirmMigrationTicket {
            project: siga.clone(),
            kind: crate::tickets::InstructionKind::Migration,
        });
        let buf = render_at(&f.app, 160, 40, None);
        assert_has(&buf, "Criar o ticket de migração das instruções de siga?");
        assert_has(&buf, "s criar · qualquer outra tecla volta");
    }

    /// Review of the NS-94, 2: the ticket open is named by its kind.
    #[test]
    fn the_ticket_open_is_named_by_its_kind() {
        let (mut f, _, _) = with_epic_tree();
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("siga");
        std::fs::create_dir_all(dir.join(".nick")).unwrap();
        let siga = project(1, "siga", dir.to_str().unwrap());
        for (kind, expected) in [
            (
                crate::tickets::InstructionKind::Migration,
                "Ticket de migração aberto: NS-9",
            ),
            (
                crate::tickets::InstructionKind::Cleanup,
                "Ticket de limpeza aberto: NS-9",
            ),
        ] {
            f.app.dialog = Some(Dialog::ProjectInstructions(Box::new(InstructionsView {
                project: siga.clone(),
                report: crate::instructions::inspect(&dir),
                open_ticket: Some("NS-9".into()),
                open_kind: kind,
                last: None,
                alert: None,
                consumption: None,
                focus: InstructionsButton::Close,
            })));
            let flat = flat(&render_at(&f.app, 160, 40, None));
            assert!(flat.contains(expected), "{expected}\n{flat}");
        }
    }

    // ---- NS-94, passo 7: o alerta da limpeza (D14) ----

    /// The alert of a project: a red line on its panel and the `i` of the help in red, with
    /// "(limpeza pendente)"; nothing of it without the alert.
    #[test]
    fn the_alert_of_the_instructions_is_red_on_the_panel_and_the_help() {
        let mut f = fixture();
        f.app.rows = vec![Row {
            project: project(1, "alfa", "/w/alfa"),
            availability: Availability::Available,
            jira_url: None,
            jail: None,
            missing: Vec::new(),
            instructions_alert: Some("Limpeza das instruções nunca foi feita.".into()),
        }];
        f.app.tree.open(MODULE);
        f.app.relayout();
        f.app.select(NodeId::Project(1));
        let buffer = render_at(&f.app, 160, 40, None);
        let (y, x) = find(&buffer, "Limpeza das instruções pendente").unwrap();
        assert_eq!(buffer[(x, y)].fg, Color::Red);
        let flat: String = text(&buffer)
            .lines()
            .map(|l| {
                l.replace(['│', '┃'], " ")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            flat.contains(
                "Limpeza das instruções pendente: Limpeza das instruções nunca foi feita. Tecla i."
            ),
            "{}",
            text(&buffer)
        );
        assert!(help_text(&f.app).contains(" · i instruções (limpeza pendente) · "));
        let (y, x) = find(&buffer, "i instruções (limpeza pendente)").unwrap();
        for dx in 0..31 {
            assert_eq!(buffer[(x + dx, y)].fg, Color::Red, "column {dx}");
        }
        let (y, x) = find(&buffer, "c configuração").unwrap();
        assert_ne!(buffer[(x, y)].fg, Color::Red, "only the i");
        f.app.rows[0].instructions_alert = None;
        let buffer = render_at(&f.app, 160, 40, None);
        assert!(find(&buffer, "pendente").is_none(), "{}", text(&buffer));
        assert!(help_text(&f.app).contains(" · i instruções · "));
    }

    /// Broken by the width, the red item stays red on both rows of the help.
    #[test]
    fn the_red_item_of_the_help_stays_red_when_broken() {
        let item = "i instruções (limpeza pendente)";
        for (row, expected) in [
            ("c configuração · i instruções", vec![(17, 12)]),
            ("(limpeza pendente) · u uso", vec![(0, 18)]),
            ("a · i instruções (limpeza pendente) · u", vec![(4, 31)]),
            ("u uso · q sair", vec![]),
        ] {
            assert_eq!(red_ranges(row, item), expected, "{row}");
        }
    }

    /// The dialog with the alert: the reasons in red, the validation, the growth since the last
    /// cleanup, its date and reduction, its consumption and the button of a cleanup; the
    /// buttons always on a screen of 80×24.
    #[test]
    fn the_dialog_shows_the_alert_the_validation_the_growth_and_the_consumption() {
        let (mut f, _, _) = with_epic_tree();
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("siga");
        std::fs::create_dir_all(dir.join(".nick")).unwrap();
        crate::docs::adopt_instructions(
            &dir,
            &[
                crate::instructions::Item::Agents,
                crate::instructions::Item::Claude,
                crate::instructions::Item::Quality,
                crate::instructions::Item::History,
                crate::instructions::Item::HistoryLine,
            ],
        )
        .unwrap();
        let report = crate::instructions::inspect(&dir);
        let last = crate::db::InstructionCleanup {
            ticket_id: 1,
            ticket_key: "NS-9".into(),
            before: "{\"AGENTS.md\":{\"bytes\":9216,\"id\":\"a\"}}".into(),
            finished_at: "2026-12-01T10:00:00Z".into(),
            after: "{\"AGENTS.md\":{\"bytes\":1024,\"id\":\"b\"}}".into(),
            kind: crate::tickets::InstructionKind::Cleanup,
            before_check: None,
            after_check: None,
        };
        let growth = crate::instructions::growth(&report, &last).unwrap();
        let alert =
            format!("As instruções cresceram {growth}% desde a última limpeza (limite: 25%).");
        let siga = project(1, "siga", dir.to_str().unwrap());
        let view = |consumption: Option<&str>| InstructionsView {
            project: siga.clone(),
            report: crate::instructions::inspect(&dir),
            open_ticket: None,
            open_kind: crate::tickets::InstructionKind::Migration,
            last: Some(last.clone()),
            alert: Some(alert.clone()),
            consumption: consumption.map(str::to_string),
            focus: InstructionsButton::CreateTicket,
        };
        f.app.dialog = Some(Dialog::ProjectInstructions(Box::new(view(Some(
            "Claude ↑10  cache 20  ↓3",
        )))));
        let buf = render_at(&f.app, 160, 40, None);
        let (y, x) = find(&buf, "Limpeza das instruções pendente:").unwrap();
        assert_eq!(buf[(x, y)].fg, Color::Red);
        let (state, _) = find(&buf, "Padrão em dia.").unwrap();
        assert_eq!(y, state + 1, "right below the state");
        let flat = flat(&buf);
        for s in [
            format!("Limpeza das instruções pendente: {alert}"),
            "Validação: 0 falhas, 0 avisos.".to_string(),
            format!("Crescimento desde a última limpeza: {growth}%."),
            "Última limpeza registrada: 2026-12-01, ticket NS-9: 9,0 KiB → 1,0 KiB (−89%)."
                .to_string(),
            "Consumo da última limpeza: Claude ↑10  cache 20  ↓3.".to_string(),
            "[ Criar ticket de limpeza ]   [ Fechar ]".to_string(),
        ] {
            assert!(flat.contains(&s), "{s}\n{flat}");
        }
        f.app.dialog = Some(Dialog::ProjectInstructions(Box::new(view(None))));
        let buf = render_at(&f.app, 80, 24, None);
        let flat_small = super::tests::flat(&buf);
        assert!(
            flat_small.contains("[ Criar ticket de limpeza ]"),
            "the buttons on 80×24:\n{}",
            text(&buf)
        );
        let buf = render_at(&f.app, 160, 40, None);
        assert!(
            super::tests::flat(&buf).contains("Consumo da última limpeza: sem dados."),
            "{}",
            text(&buf)
        );
    }

    /// Review of the NS-92, 5: many warnings in a small terminal never push the buttons out of
    /// the box; the rows that do not fit are cut, with a row that says how many.
    #[test]
    fn many_warnings_keep_the_buttons_of_the_instructions_on_the_screen() {
        let (mut f, _, _) = with_epic_tree();
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("siga");
        std::fs::create_dir_all(dir.join("docs/regras")).unwrap();
        for n in 0..25 {
            std::fs::write(
                dir.join(format!("docs/regras/r{n:02}.md")),
                // NS-94: a content of its own, so no repetition between them (D4).
                format!("{n:02}{}", "a".repeat(8_998)),
            )
            .unwrap();
        }
        let siga = project(1, "siga", dir.to_str().unwrap());
        f.app.dialog = Some(Dialog::ProjectInstructions(Box::new(InstructionsView {
            project: siga,
            report: crate::instructions::inspect(&dir),
            open_ticket: None,
            open_kind: crate::tickets::InstructionKind::Migration,
            last: None,
            alert: None,
            consumption: None,
            focus: InstructionsButton::CreateTicket,
        })));
        let buf = render_at(&f.app, 80, 24, None);
        assert_has(&buf, " Instruções do projeto ");
        assert_has(&buf, "[ Fechar ]");
        let (y, x) = find(&buf, "[ Criar ticket de migração ]")
            .unwrap_or_else(|| panic!("the button in focus is not on the screen:\n{}", text(&buf)));
        assert!(
            buf[(x, y)].modifier.contains(Modifier::REVERSED),
            "in focus"
        );
        assert!(
            text(&buf).contains("linhas que não cabem: aumente o terminal para ver tudo"),
            "{}",
            text(&buf)
        );
        // In a large one, every warning shows and nothing is cut.
        let buf = render_at(&f.app, 160, 60, None);
        assert_has(&buf, "! docs/regras/r24.md tem 8,8 KiB (9000 bytes)");
        assert!(!text(&buf).contains("aumente o terminal"));
    }

    #[test]
    fn the_dialogs_of_the_epic() {
        let (mut f, _, _) = with_epic_tree();
        let epic = f
            .app
            .epic(f.app.project_epics(f.app.project_rows()[0].project.id)[0].id)
            .unwrap()
            .clone();
        let p = epic.project_id;
        f.app.dialog = Some(Dialog::NewTicket {
            project_id: p,
            item: NewItem::Epic,
            title: String::new(),
            jira_id: String::new(),
            focus: TicketField::Title,
        });
        let buffer = render(&f.app);
        assert_has(&buffer, " Novo épico ");
        assert_has(
            &buffer,
            "ID do Jira (opcional; vazio gera um ID provisório):",
        );
        f.app.dialog = Some(Dialog::ConfirmHideEpic {
            epic: epic.clone(),
            tickets: 3,
        });
        assert!(flat(&render(&f.app)).contains(
            "Ocultar o épico EPIC-1? O ramo inteiro (3 tickets) sai da árvore e volta com f. (s/N)"
        ));
        for (tickets, text) in [(1, "(1 ticket)"), (0, "(0 tickets)")] {
            f.app.dialog = Some(Dialog::ConfirmHideEpic {
                epic: epic.clone(),
                tickets,
            });
            assert!(
                flat(&render(&f.app)).contains(&format!("O ramo inteiro {text} sai")),
                "{tickets}"
            );
        }
        f.app.dialog = Some(Dialog::EditEpicTitle {
            epic: epic.clone(),
            input: "Plano".into(),
        });
        assert_has(&render(&f.app), " Editar título do épico ");
        f.app.dialog = Some(Dialog::EditEpicId {
            epic: epic.clone(),
            input: "EPIC-1".into(),
        });
        let buffer = render(&f.app);
        assert_has(&buffer, " Editar ID do épico ");
        assert_has(&buffer, "Novo ID do épico (ex: SC-123):");
        f.app.dialog = Some(Dialog::ConfirmEditEpicId {
            epic: epic.clone(),
            new: "EPIC-2".into(),
            moves: true,
        });
        assert!(flat(&render(&f.app)).contains(
            "Trocar o ID EPIC-1 por EPIC-2? A pasta .nick/docs/EPIC-1/ será renomeada para \
             .nick/docs/EPIC-2/."
        ));
        let ticket = f
            .app
            .tickets
            .values()
            .flatten()
            .find(|t| t.key == "NS-1")
            .unwrap()
            .clone();
        f.app.dialog = Some(Dialog::MoveTicket {
            ticket,
            choices: vec![None, Some(epic.clone())],
            index: 0,
        });
        let buffer = render(&f.app);
        assert_has(&buffer, " Mover ticket ");
        assert_has(&buffer, "Ticket NS-1 — Dentro");
        assert_has(&buffer, "> Sem épico");
        assert_has(&buffer, "EPIC-1 — Plano longo (atual)");
        assert_eq!(
            last_line(&buffer),
            "↑/↓ escolher · Enter mover · Esc cancelar"
        );
        // "Abrir agente" of an epic names it.
        f.app.dialog = Some(Dialog::ChooseRole {
            project: "/proj".into(),
            holder: (&epic).into(),
            precheck: precheck(true),
            types: StageType::epic_menu(false, false),
            index: 0,
        });
        let buffer = render(&f.app);
        assert_has(&buffer, "> PO");
        assert_has(&buffer, "Tech Leader");
        assert!(find(&buffer, "Desenvolvimento").is_none() && find(&buffer, "Review").is_none());
        f.app.dialog = Some(Dialog::ChooseType {
            back: Some(0),
            project: PathBuf::from("/proj"),
            holder: (&epic).into(),
            precheck: precheck(true),
            types: stages::types_of_role(
                &StageType::epic_menu(false, false),
                crate::agents::Stage::Po,
            ),
            index: 0,
        });
        let buffer = render(&f.app);
        assert_has(&buffer, "Criar ou revisar plano do épico");
        assert_has(&buffer, "Épico EPIC-1 — Plano longo");
        assert!(find(&buffer, "Desenvolvimento").is_none());
    }

    #[test]
    fn the_removal_confirmation_counts_the_epics_only_when_there_are_any() {
        let question = |epics| removal_question("alfa", "/w/alfa", 2, 0, 0, epics);
        assert_eq!(
            question(0),
            "Remover o projeto alfa (/w/alfa) do nick? Os arquivos do projeto não são tocados. \
             Os 2 tickets dele (inclusive os ocultos) serão apagados do banco. (s/N)"
        );
        assert_eq!(
            question(1),
            "Remover o projeto alfa (/w/alfa) do nick? Os arquivos do projeto não são tocados. \
             Os 2 tickets dele (inclusive os ocultos) serão apagados do banco. O épico dele será \
             apagado do banco. (s/N)"
        );
        assert_eq!(
            removal_question("alfa", "/w/alfa", 0, 0, 0, 3),
            "Remover o projeto alfa (/w/alfa) do nick? Os arquivos do projeto não são tocados. \
             Os 3 épicos dele (inclusive os ocultos) serão apagados do banco. (s/N)"
        );
    }

    /// NS-63, D3: the header of the shown agent has the title of its ticket, or of its epic, as
    /// the tree has it now: renamed (and the tree refreshed, as after every key), the new title
    /// shows and the old one is gone, with the same terminal.
    #[test]
    fn the_header_shows_the_title_of_the_ticket_or_epic_renamed() {
        let (mut f, root) = with_running(&["proj"]);
        let db = Db::open(&root.join("nick.db")).unwrap();
        let area = Rect::new(0, 0, 100, 30);
        let terminal = layout(&f.app, area).terminal;
        let buffer = render(&f.app);
        assert_has(&buffer, "proj · Dev · NS-1 · t · na jail");
        let Owner::Ticket(id) = f.app.agents[0].owner else {
            panic!("a ticket agent")
        };
        let ticket = f.app.ticket(id).unwrap().clone();
        tickets::rename(&db, &ticket, "Título novo").unwrap();
        f.app.refresh_tree();
        let buffer = render(&f.app);
        assert_has(&buffer, "proj · Dev · NS-1 · Título novo · na jail");
        assert!(find(&buffer, "NS-1 · t ·").is_none(), "{}", text(&buffer));
        assert_eq!(layout(&f.app, area).terminal, terminal, "the same terminal");
        // An agent of an epic: the title of the epic.
        let project = f.app.agents[0].project_id;
        let epic = db
            .insert_epic(project, "EPIC-1", false, "Plano do épico")
            .unwrap();
        f.app.refresh_tree();
        f.app.open_agent(
            &root.join("proj"),
            &Holder::from(&epic),
            crate::app::Opening::Prompt {
                variant: &Default::default(),
                suggestion: None,
                kind: StageType::TechLeader,
                engine: crate::agents::Engine::Claude,
                log: Path::new("/log.md"),
                checks: None,
            },
            precheck(true),
            &mut NoSpawn::default(),
        );
        assert_eq!(f.app.shown_agent().unwrap().owner, Owner::Epic(epic.id));
        assert_has(
            &render(&f.app),
            "proj · Tech Leader · EPIC-1 · Plano do épico · na jail",
        );
        crate::epics::rename(&db, &epic, "Épico renomeado").unwrap();
        f.app.refresh_tree();
        let buffer = render(&f.app);
        assert_has(
            &buffer,
            "proj · Tech Leader · EPIC-1 · Épico renomeado · na jail",
        );
        assert!(
            find(&buffer, "Plano do épico").is_none(),
            "{}",
            text(&buffer)
        );
    }

    /// NS-70: every agent shows its engine, Claude included, after its state and the mark of the
    /// jail and before the date (the date is cut first, then the engine; the stage and the state
    /// stay whole at depth 4, `an_agent_at_depth_4_keeps_its_mark_whole`).
    #[test]
    fn an_agent_shows_its_engine_after_its_state() {
        let (mut f, root) = with_running(&["fora"]);
        f.app.focus = Focus::List;
        let label = |app: &App, id: i64| {
            let agent = app.agent_record(id).unwrap().clone();
            agent_spans(app, &agent)
                .0
                .iter()
                .map(|span| span.content.to_string())
                .collect::<String>()
        };
        let id = f.app.agents[0].id;
        let live = label(&f.app, id);
        assert!(
            live.starts_with("Dev  ● vivo  [FORA DA JAIL]  Claude  "),
            "{live:?}"
        );
        let db = Db::open(&root.join("nick.db")).unwrap();
        db.connection()
            .execute("UPDATE agents SET engine = 'codex' WHERE id = ?1", [id])
            .unwrap();
        f.app.agent_ended(id, 0);
        f.app.refresh_tree();
        let stopped = label(&f.app, id);
        assert!(stopped.starts_with("Dev  parado  Codex  "), "{stopped:?}");
        assert_eq!(stopped.matches("Codex").count(), 1);
        // Its panel names the engine too.
        f.app.select(NodeId::Agent(id));
        assert_has(&render_at(&f.app, 140, 30, None), "Motor: Codex");
    }

    /// The agent at depth 4 (a ticket of an epic) keeps its stage and its state whole in the 26
    /// columns left: `Tech Leader  ● saída nova` has 25; the date is cut first.
    #[test]
    fn an_agent_at_depth_4_keeps_its_mark_whole() {
        let (mut f, root) = with_running(&["fora"]);
        f.app.focus = Focus::List;
        let db = Db::open(&root.join("nick.db")).unwrap();
        let id = f.app.agents[0].id;
        let Owner::Ticket(ticket) = f.app.agents[0].owner else {
            panic!("a ticket agent")
        };
        let project = f.app.agents[0].project_id;
        let epic = db.insert_epic(project, "EPIC-1", false, "e").unwrap();
        db.set_ticket_epic(ticket, Some(epic.id)).unwrap();
        db.connection()
            .execute(
                "UPDATE agents SET stage = 'tech_leader' WHERE id = ?1",
                [id],
            )
            .unwrap();
        f.app.refresh_tree();
        f.app.reveal_and_select(NodeId::Agent(id));
        f.app.refresh_tree();
        f.app.agents[0].unseen = true;
        f.app.relayout();
        let depth = f
            .app
            .visible()
            .iter()
            .find(|r| r.id == NodeId::Agent(id))
            .unwrap()
            .depth;
        assert_eq!(depth, 4);
        let buffer = render(&f.app);
        let (y, _) = find(&buffer, "Tech Leader").expect("the row of the agent");
        let row = list_row(&buffer, y);
        assert!(row.contains("Tech Leader  ● saída nova"), "{row:?}");
    }

    /// At depth 4, in the 40 columns, the engine never comes before the marks (review of the
    /// NS-70, finding 4, accepted by the user): with either engine, `● saída nova` stays whole and
    /// a live agent out of the jail starts with its state and the warning, as before the NS-70;
    /// the engine, after them, is what is cut (the panel of a stopped agent says it, `Motor:`,
    /// `an_agent_shows_its_engine_after_its_state`).
    #[test]
    fn at_depth_4_the_engine_never_pushes_the_marks_out() {
        for engine in ["claude", "codex"] {
            for out_of_the_jail in [false, true] {
                let (mut f, root) = with_running(&["fora"]);
                f.app.focus = Focus::List;
                let db = Db::open(&root.join("nick.db")).unwrap();
                let id = f.app.agents[0].id;
                let Owner::Ticket(ticket) = f.app.agents[0].owner else {
                    panic!("a ticket agent")
                };
                let project = f.app.agents[0].project_id;
                let epic = db.insert_epic(project, "EPIC-1", false, "e").unwrap();
                db.set_ticket_epic(ticket, Some(epic.id)).unwrap();
                db.connection()
                    .execute(
                        "UPDATE agents SET stage = 'tech_leader', engine = ?2 WHERE id = ?1",
                        rusqlite::params![id, engine],
                    )
                    .unwrap();
                f.app.refresh_tree();
                f.app.reveal_and_select(NodeId::Agent(id));
                f.app.refresh_tree();
                f.app.agents[0].unseen = !out_of_the_jail;
                f.app.agents[0].jail = !out_of_the_jail;
                f.app.relayout();
                let buffer = render(&f.app);
                let (y, _) = find(&buffer, "Tech Leader").expect("the row of the agent");
                let row = list_row(&buffer, y);
                let expected = if out_of_the_jail {
                    "Tech Leader  ● vivo  [FORA"
                } else {
                    "Tech Leader  ● saída nova"
                };
                assert!(
                    row.contains(expected),
                    "{engine} {out_of_the_jail}: {row:?}"
                );
            }
        }
    }

    // ----- NS-51: the cat Nick at the bottom of the column on the left -----

    use crate::mascot::tests::{APPROVED_BLINK, APPROVED_PALETTE, APPROVED_REST, showing};
    use crate::mascot::{MASCOT_COLS, MASCOT_ROWS, Pose};

    /// The index of the 256 palette of each letter (the table of D8 of the plan), independent
    /// of `nearest_256`.
    const APPROVED_INDEXED: [(char, u8); 7] = [
        ('D', 235),
        ('B', 240),
        ('C', 180),
        ('W', 255),
        ('E', 74),
        ('K', 233),
        ('P', 181),
    ];

    fn approved_color(letter: char, truecolor: bool) -> Option<Color> {
        if truecolor {
            APPROVED_PALETTE
                .iter()
                .find(|(key, _)| *key == letter)
                .map(|(_, (r, g, b))| Color::Rgb(*r, *g, *b))
        } else {
            APPROVED_INDEXED
                .iter()
                .find(|(key, _)| *key == letter)
                .map(|(_, index)| Color::Indexed(*index))
        }
    }

    /// The inside of the column on the left of `app` on a screen `width` x `height`.
    fn column_inner(app: &App, width: u16, height: u16) -> Rect {
        Block::bordered().inner(layout(app, Rect::new(0, 0, width, height)).list)
    }

    /// The fixture with `n` projects, the module open (more nodes than rows at 30 rows).
    fn with_projects(n: usize) -> Fixture {
        let mut f = fixture();
        let root = std::fs::canonicalize(f._tmp.path()).unwrap();
        let db = Db::open(&root.join("nick.db")).unwrap();
        for i in 0..n {
            let dir = root.join(format!("p{i:02}"));
            std::fs::create_dir_all(&dir).unwrap();
            db.insert_project("auto_scrum", &format!("p{i:02}"), dir.to_str().unwrap())
                .unwrap();
        }
        f.app.refresh_tree();
        f.app
            .tree
            .open(NodeId::Module(crate::modules::ModuleKind::AutoScrum));
        f.app.refresh_tree();
        f
    }

    /// The cells of `rect` with a half block (`▀`/`▄`).
    fn half_blocks(buffer: &Buffer, rect: Rect) -> usize {
        rect.positions()
            .filter(|p| ["▀", "▄"].contains(&buffer[(p.x, p.y)].symbol()))
            .count()
    }

    #[test]
    fn the_cat_needs_15_rows_and_17_columns_inside_the_column() {
        let inner = |width, height| Rect::new(1, 1, width, height);
        assert_eq!(mascot_area(inner(38, 14)), None);
        assert_eq!(content_area(inner(38, 14)), inner(38, 14));
        for height in [15, 16] {
            assert_eq!(
                mascot_area(inner(38, height)),
                Some(Rect::new(1, 1 + height - 7, MASCOT_COLS, MASCOT_ROWS)),
                "{height}"
            );
            assert_eq!(
                content_area(inner(38, height)),
                Rect::new(1, 1, 38, height - 7),
                "{height}"
            );
        }
        assert_eq!(mascot_area(inner(16, 20)), None);
        assert_eq!(content_area(inner(16, 20)), inner(16, 20));
        assert_eq!(mascot_area(inner(17, 20)), Some(Rect::new(1, 14, 17, 7)));
        // The bubble: 17 + 1 + 17 columns.
        assert_eq!(bubble_area(inner(34, 20)), None);
        assert_eq!(bubble_area(inner(35, 20)), Some(Rect::new(19, 18, 17, 3)));
        assert_eq!(bubble_area(inner(38, 14)), None, "no cat, no bubble");
    }

    /// Criterion 1: every cell of the cat is the one the literal copy of the approved art
    /// says (symbol, fg, bg), in both poses, with and without truecolor, on the tree and on the
    /// settings; the transparent ones are the background of the column, inside its border.
    #[test]
    fn the_cat_is_drawn_pixel_by_pixel_inside_the_border() {
        let mut f = fixture();
        for screen in [Screen::Tree, Screen::Settings] {
            for (pose, pixels) in [(Pose::Rest, APPROVED_REST), (Pose::Blink, APPROVED_BLINK)] {
                for truecolor in [true, false] {
                    f.app.screen = screen;
                    f.app.set_mascot(showing(pose, false));
                    f.app.set_truecolor(truecolor);
                    let buffer = render(&f.app);
                    let inner = column_inner(&f.app, 100, 30);
                    let cat = mascot_area(inner).expect("room for the cat");
                    assert_eq!((cat.x, cat.y + cat.height), (inner.x, inner.bottom()));
                    let case = format!("{screen:?} {pose:?} truecolor={truecolor}");
                    for row in 0..MASCOT_ROWS {
                        for col in 0..MASCOT_COLS {
                            let top = pixels[usize::from(2 * row)].chars().nth(col.into());
                            let bottom = pixels[usize::from(2 * row + 1)].chars().nth(col.into());
                            let (top, bottom) = (
                                top.and_then(|c| approved_color(c, truecolor)),
                                bottom.and_then(|c| approved_color(c, truecolor)),
                            );
                            let (symbol, fg, bg) = match (top, bottom) {
                                (Some(t), Some(b)) => ("▀", t, b),
                                (Some(t), None) => ("▀", t, Color::Reset),
                                (None, Some(b)) => ("▄", b, Color::Reset),
                                (None, None) => (" ", Color::Reset, Color::Reset),
                            };
                            let cell = &buffer[(cat.x + col, cat.y + row)];
                            assert_eq!(
                                (cell.symbol(), cell.fg, cell.bg),
                                (symbol, fg, bg),
                                "{case}: row {row}, column {col}"
                            );
                        }
                    }
                    // The border stays: the left side on her rows and the bottom under her.
                    let list = layout(&f.app, Rect::new(0, 0, 100, 30)).list;
                    for y in cat.y..cat.bottom() {
                        assert_eq!(buffer[(list.x, y)].symbol(), "┃", "{case}: {y}");
                    }
                    assert_eq!(buffer[(list.x, list.bottom() - 1)].symbol(), "┗", "{case}");
                    for x in cat.x..cat.right() {
                        assert_eq!(buffer[(x, list.bottom() - 1)].symbol(), "━", "{case}");
                    }
                }
            }
        }
    }

    /// Criterion 3: below 15 rows (or 17 columns) inside the column, no cat, and the tree takes
    /// the whole inside; at 15 the cat on the last 7 and the tree on the 8 above.
    #[test]
    fn the_cat_goes_away_when_the_column_is_too_short_or_narrow() {
        let f = with_projects(30);
        let height_for = |rows: u16| {
            (5..80)
                .find(|h| column_inner(&f.app, 100, *h).height == rows)
                .expect("a height with that inside")
        };
        for rows in [14, 15, 16] {
            let height = height_for(rows);
            let buffer = render_at(&f.app, 100, height, None);
            let inner = column_inner(&f.app, 100, height);
            let tree_rows = if rows >= 15 { rows - 7 } else { rows };
            // The tree, more nodes than rows, down to its last row.
            for y in inner.y..inner.y + tree_rows {
                assert!(
                    !list_row(&buffer, y).trim().is_empty(),
                    "{rows}: row {y} empty\n{}",
                    text(&buffer)
                );
            }
            if rows >= 15 {
                let cat = Rect::new(inner.x, inner.y + tree_rows, MASCOT_COLS, 7);
                assert!(half_blocks(&buffer, cat) > 50, "{rows}: the cat");
                assert_eq!(half_blocks(&buffer, inner), half_blocks(&buffer, cat));
                // Nothing of the tree under the tree's last row, but the cat.
                for y in cat.y..cat.bottom() {
                    let rest: String = (cat.right()..inner.right())
                        .map(|x| buffer[(x, y)].symbol().to_string())
                        .collect();
                    assert_eq!(rest.trim(), "", "{rows}: row {y}");
                }
            } else {
                assert_eq!(half_blocks(&buffer, inner), 0, "{rows}: no cat");
            }
        }
        // A narrow window: the column of 18 columns outside, 16 inside.
        let buffer = render_at(&f.app, 36, 30, None);
        let inner = column_inner(&f.app, 36, 30);
        assert_eq!(inner.width, 16);
        assert_eq!(half_blocks(&buffer, inner), 0, "narrow: no cat");
        let buffer = render_at(&f.app, 38, 30, None);
        let inner = column_inner(&f.app, 38, 30);
        assert_eq!(inner.width, 17);
        assert!(half_blocks(&buffer, inner) > 50, "17 columns: the cat");
    }

    /// Criterion 4: with the bubble open, its three rows byte by byte on her right, one column
    /// away; on a column too narrow for it, the cat without the bubble.
    #[test]
    fn the_bubble_is_on_the_right_of_the_cat_when_it_fits() {
        let mut f = fixture();
        for pose in [Pose::Rest, Pose::Blink] {
            f.app.set_mascot(showing(pose, true));
            let buffer = render(&f.app);
            let inner = column_inner(&f.app, 100, 30);
            let cat = mascot_area(inner).unwrap();
            let row = |y: u16, from: u16, width: u16| -> String {
                (from..from + width)
                    .map(|x| buffer[(x, y)].symbol().to_string())
                    .collect()
            };
            let x = cat.right() + 1;
            assert_eq!(row(cat.y + 4, x, 17), "╭───────────────╮", "{pose:?}");
            assert_eq!(row(cat.y + 5, x, 17), "│Miau!          │", "{pose:?}");
            assert_eq!(row(cat.y + 6, x, 17), "╰───────────────╯", "{pose:?}");
            assert_eq!(row(cat.y + 4, cat.right(), 1), " ", "one column of space");
            for y in cat.y..cat.y + 4 {
                assert_eq!(row(y, x, 17).trim(), "", "{pose:?}: above the bubble");
            }
        }
        // 66 columns: the column of 33 outside, 31 inside: no room for the bubble.
        let buffer = render_at(&f.app, 66, 30, None);
        let inner = column_inner(&f.app, 66, 30);
        assert!(inner.width < 35);
        assert!(half_blocks(&buffer, inner) > 50, "the cat is there");
        assert!(!text(&buffer).contains("Miau!"), "{}", text(&buffer));
        assert!(!text(&buffer).contains('╭'));
        // Without the bubble open, no bubble.
        f.app.set_mascot(showing(Pose::Rest, false));
        assert!(!text(&render(&f.app)).contains("Miau!"));
    }

    /// Criterion 5: the cat changes nothing of the layout: the areas of the loop (the PTY of each
    /// agent, the header, the mouse) are the same whatever the pose and the bubble.
    #[test]
    fn the_cat_changes_neither_the_layout_nor_the_size_of_the_terminals() {
        let (mut f, _) = with_running(&["proj", "fora"]);
        let area = Rect::new(0, 0, 100, 30);
        let mut seen = Vec::new();
        for pose in [Pose::Rest, Pose::Blink] {
            for meowing in [false, true] {
                f.app.set_mascot(showing(pose, meowing));
                let areas = layout(&f.app, area);
                let terminals: Vec<Rect> = f
                    .app
                    .agents()
                    .iter()
                    .map(|agent| agent_area(&f.app, area, agent))
                    .collect();
                render_at(&f.app, 100, 30, None);
                seen.push((areas, terminals));
            }
        }
        assert!(seen.iter().all(|s| *s == seen[0]), "{seen:?}");
    }

    // ---- the colors of the stages and of the epic (NS-45) ----

    #[test]
    fn the_colors_of_the_stages_and_of_the_epic() {
        assert_eq!(stage_color(TicketStage::Open), Color::White);
        assert_eq!(STAGE_BLUE, Color::LightBlue);
        assert_ne!(STAGE_BLUE, FOCUS_COLOR, "not the cyan of the focus (NS-37)");
        assert_eq!(STAGE_ORANGE, Color::Indexed(208));
        assert_eq!(EPIC_COLOR, Color::Magenta);
        assert_eq!(
            TicketStage::ALL.map(stage_color),
            [
                Color::White,
                STAGE_BLUE,
                STAGE_BLUE,
                STAGE_ORANGE,
                STAGE_ORANGE,
                Color::Green,
                STAGE_GRAY
            ]
        );
        for stage in TicketStage::ALL {
            let mark = stage_mark(stage.key());
            assert_eq!(mark.style.fg, Some(stage_color(stage)), "{stage:?}");
        }
        assert_eq!(stage_mark("open").content, "[Aberto]");
        assert_eq!(stage_mark("done").content, "[✓ Concluído]");
        // An unknown key shows raw, with no color.
        let raw = stage_mark("archived");
        assert_eq!((raw.content.as_ref(), raw.style.fg), ("[archived]", None));
        // On the panel (no brackets), raw and with no color too, as before the NS-45.
        let raw = stage_span("archived", false);
        assert_eq!((raw.content.as_ref(), raw.style.fg), ("archived", None));
    }

    /// The mark of each stage on the tree and the "Etapa atual:" of the panel, in its color; a
    /// hidden ticket keeps the color, dimmed.
    #[test]
    fn each_stage_shows_in_its_color_on_the_tree_and_on_the_panel() {
        let (mut f, root) = with_tree();
        let db = Db::open(&root.join("nick.db")).unwrap();
        let NodeId::Ticket(id) = tnode(&f.app, "NS-1") else {
            unreachable!()
        };
        f.app.select(NodeId::Ticket(id));
        // The six of before (NS-61: Rejeitado is gray in the whole label, in
        // `a_rejected_ticket_is_gray_with_its_mark_on_the_tree_and_on_the_panel`).
        for stage in TicketStage::ALL
            .into_iter()
            .filter(|s| *s != TicketStage::Rejected)
        {
            db.connection()
                .execute(
                    "UPDATE tickets SET stage = ?2 WHERE id = ?1",
                    rusqlite::params![id, stage.key()],
                )
                .unwrap();
            f.app.refresh_tree();
            let buffer = render_at(&f.app, 140, 30, None);
            let mark = stage_mark(stage.key()).content.to_string();
            let (y, x) = find(&buffer, &format!("NS-1  {mark}")).unwrap();
            for i in 0..mark.chars().count() as u16 {
                assert_eq!(
                    buffer[(x + 6 + i, y)].fg,
                    stage_color(stage),
                    "{stage:?} tree"
                );
            }
            assert_eq!(buffer[(x, y)].fg, Color::Reset, "the ID with no color");
            let label = if stage == TicketStage::Done {
                mark.clone()
            } else {
                stage.label().to_string()
            };
            let (y, x) = find(&buffer, &format!("Etapa atual: {label}")).unwrap();
            assert_eq!(
                buffer[(x + 13, y)].fg,
                stage_color(stage),
                "{stage:?} panel"
            );
            assert_eq!(buffer[(x, y)].fg, Color::Reset);
        }
        // The hidden NS-3, in Aberto: white and dimmed.
        f.app.tree.show_hidden = true;
        f.app.refresh_tree();
        let buffer = render_at(&f.app, 140, 30, None);
        let (y, x) = find(&buffer, "NS-3  [Aberto]").unwrap();
        assert_eq!(buffer[(x + 6, y)].fg, Color::White);
        assert!(buffer[(x + 6, y)].modifier.contains(Modifier::DIM));
    }

    #[test]
    fn the_id_and_the_title_of_the_epic_are_purple_on_the_tree() {
        let (mut f, db, _) = with_epic_tree();
        let buffer = render(&f.app);
        let (y, x) = find(&buffer, "EPIC-1  [épico]  [aberto]  Pla").unwrap();
        assert_eq!(buffer[(x, y)].fg, EPIC_COLOR, "the ID");
        assert_eq!(buffer[(x + 27, y)].fg, EPIC_COLOR, "the title");
        assert_eq!(
            buffer[(x + 17, y)].fg,
            Color::Reset,
            "[aberto] with no color"
        );
        assert_eq!(buffer[(x + 8, y)].fg, Color::Reset, "[épico] with no color");
        assert!(buffer[(x + 8, y)].modifier.contains(Modifier::BOLD));
        // Hidden: still purple, dimmed.
        let epic = db
            .list_epics(f.app.project_rows()[0].project.id, true)
            .unwrap()[0]
            .clone();
        db.hide_epic(epic.id).unwrap();
        f.app.tree.show_hidden = true;
        f.app.refresh_tree();
        let buffer = render(&f.app);
        let (y, x) = find(&buffer, "EPIC-1  [épico]").unwrap();
        assert_eq!(buffer[(x, y)].fg, EPIC_COLOR);
        assert!(buffer[(x, y)].modifier.contains(Modifier::DIM));
    }

    #[test]
    fn the_history_shows_the_source_and_the_empty_one_the_current_stage() {
        let (mut f, _) = with_tree();
        f.app.select(tnode(&f.app, "NS-1"));
        f.app.refresh_tree();
        let detail = f.app.ticket_detail.as_mut().unwrap();
        detail.changes = vec![
            sourced("open", "po", "agent_opening", "2026-11-21T10:19:00Z"),
            sourced("po", "open", "operator", "2026-11-21T10:20:00Z"),
            sourced("open", "review", "cron", "2026-11-21T10:21:00Z"),
        ];
        let buffer = render_at(&f.app, 140, 30, None);
        assert_has(
            &buffer,
            "  2026-11-21 10:19 UTC  Aberto → PO  (abertura de agente)",
        );
        assert_has(&buffer, "  2026-11-21 10:20 UTC  PO → Aberto  (operador)");
        assert_has(&buffer, "  2026-11-21 10:21 UTC  Aberto → Review  (cron)");
        // Empty: the stage it started in is the current one, for a new and for an old ticket.
        for (stage, label) in [("open", "Aberto"), ("po", "PO")] {
            let detail = f.app.ticket_detail.as_mut().unwrap();
            detail.changes.clear();
            detail.ticket.stage = stage.into();
            assert_has(
                &render_at(&f.app, 140, 30, None),
                &format!("Nenhuma mudança: o ticket começou em {label}."),
            );
        }
    }

    #[test]
    fn the_dialog_of_the_stage_marks_aberto_as_the_current_one() {
        let mut f = fixture();
        f.app.dialog = Some(Dialog::ChooseTicketStage {
            ticket: staged(1, "NS-12", "Título", "open", false),
            index: 0,
        });
        let buffer = render(&f.app);
        assert_has(&buffer, "> Aberto (atual)");
        assert_has(&buffer, "  Concluído");
    }

    // ---- the done epic and the filter of the done ones (NS-54, D7) ----

    #[test]
    /// The mark right after `[épico]` (decision of the user in the validation of the NS-54): at
    /// the end of the row, after the title, the cut at 40 columns took it away.
    fn the_label_of_a_done_epic_has_its_mark_right_after_the_mark_of_the_epic() {
        let mut epic = Epic {
            id: 1,
            project_id: 1,
            key: "EPIC-1".into(),
            is_provisional: false,
            title: "Plano".into(),
            created_at: String::new(),
            hidden_at: None,
            done_at: Some("2026-11-22T10:00:00Z".into()),
        };
        let (spans, style) = epic_spans(&epic);
        assert_eq!(spans_text(&spans), "EPIC-1  [épico]  [concluído]  Plano");
        assert_eq!(spans[3].content, "  [concluído]");
        assert_eq!(spans[3].style.fg, None, "no new color");
        assert!(!style.add_modifier.contains(Modifier::DIM));
        assert_eq!(spans[0].style.fg, Some(EPIC_COLOR), "the purple stays");
        assert_eq!(spans[5].style.fg, Some(EPIC_COLOR), "on the title too");
        epic.is_provisional = true;
        epic.hidden_at = Some("x".into());
        assert_eq!(
            spans_text(&epic_spans(&epic).0),
            "EPIC-1  [épico]  [concluído]  Plano  [provisório]  [oculto]"
        );
        // At depth 2 the label has 30 columns (40, less the border, `> `, the indent and the
        // arrow): with an ID of 8 characters (a provisional one) the mark still fits whole.
        epic.key = "0a1b2c3d".into();
        epic.title = "Painel do nick em Rust".into();
        let text = spans_text(&epic_spans(&epic).0);
        assert_eq!(
            text.chars().take(30).collect::<String>(),
            "0a1b2c3d  [épico]  [concluído]",
            "{text}"
        );
        // An open epic: `[aberto]` in the same place, whole in the 30 columns too.
        epic.done_at = None;
        epic.is_provisional = false;
        epic.hidden_at = None;
        assert_eq!(
            spans_text(&epic_spans(&epic).0),
            "0a1b2c3d  [épico]  [aberto]  Painel do nick em Rust"
        );
    }

    #[test]
    fn the_panel_of_an_epic_says_its_state() {
        let (mut f, _, _) = with_epic_tree();
        let buffer = render(&f.app);
        assert_has(&buffer, "Estado: aberto");
        assert!(find(&buffer, "[concluído]").is_none());
        let detail = f.app.epic_detail.as_mut().unwrap();
        detail.epic.done_at = Some("2026-11-22T10:05:00Z".into());
        let buffer = render(&f.app);
        assert_has(&buffer, "Épico EPIC-1 — Plano longo  [concluído]");
        assert_has(&buffer, "Estado: concluído em 2026-11-22 10:05 UTC");
        let (tickets, _) = find(&buffer, "Tickets: 1").unwrap();
        let (state, _) = find(&buffer, "Estado: concluído").unwrap();
        assert_eq!(tickets + 1, state, "right after the tickets");
        // A date out of the format is shown as it is, printable (the mold of `short_date`).
        f.app.epic_detail.as_mut().unwrap().epic.done_at = Some("ontem\x07".into());
        assert_has(&render(&f.app), "Estado: concluído em ontem?");
    }

    #[test]
    fn the_help_of_the_epic_has_c_and_the_filters_have_d() {
        let (mut f, _, _) = with_epic_tree();
        assert_eq!(
            help_text(&f.app),
            "↑/↓ mover · →/Enter abrir · ← fechar/subir · a novo ticket · e editar título · \
             o ocultar/restaurar · c concluir/reabrir · g abrir agente · i editar ID · \
             u uso · f mostrar ocultos · d esconder concluídos · v agentes ativos · q sair"
        );
        f.app.tree.hide_done = true;
        assert!(
            help_text(&f.app)
                .ends_with("f mostrar ocultos · d mostrar concluídos · v agentes ativos · q sair"),
            "{}",
            help_text(&f.app)
        );
        f.app.tree.show_hidden = true;
        f.app.tree.only_active = true;
        assert!(
            help_text(&f.app)
                .ends_with("f esconder ocultos · d mostrar concluídos · v mostrar tudo · q sair")
        );
    }

    /// The 18 places of the tree (NS-57: 8 before; NS-96: 11 before) with the 8 combinations of the three filters,
    /// and the settings.
    #[test]
    fn help_states_has_every_combination_of_the_three_filters() {
        assert_eq!(HELP_STATES.len(), 161);
        let tree = [
            Place::Module,
            Place::Project,
            Place::Epic,
            Place::Ticket,
            Place::LiveAgent,
            Place::LiveAgentInJail,
            Place::LiveAgentReleased,
            Place::StoppedAgent,
            Place::StoppedAgentInJail,
            Place::ArchivedAgent,
            Place::ElsewhereAgent,
            Place::ReviewChecksRunning,
            Place::ReviewChecksWaiting,
            Place::ReviewChecksInterrupted,
            Place::LiveAgentChecksRunning,
            Place::LiveAgentChecksWaiting,
            Place::StoppedAgentChecksRunning,
            Place::StoppedAgentChecksWaiting,
            Place::LiveAgentChecksInterrupted,
            Place::StoppedAgentChecksInterrupted,
        ];
        for place in tree {
            for hidden in [false, true] {
                for done in [false, true] {
                    for active in [false, true] {
                        assert!(
                            HELP_STATES.contains(&(place, hidden, done, active)),
                            "{place:?} {hidden} {done} {active}"
                        );
                    }
                }
            }
        }
        assert!(HELP_STATES.contains(&(Place::Settings, false, false, false)));
        // 89 states, the 89 combinations above among them: no state twice.
    }

    // --- NS-55: the marquee of the selected node, and the `…` of the others. ---

    /// A tree with long rows of every kind: a project with a long name (depth 1), an epic with
    /// a long title (depth 2), the ticket NS-10 with accents (precomposed and combining), a cat
    /// and a wide character, the ticket NS-11 in Tech Leader with an ASCII-ish title and an agent
    /// not live (depth 3), and the short NS-12. Every branch open, the module selected.
    fn with_long() -> Fixture {
        let mut f = fixture();
        let root = std::fs::canonicalize(f._tmp.path()).unwrap();
        let dir = root.join("alfa");
        std::fs::create_dir_all(dir.join(".nick")).unwrap();
        std::fs::write(dir.join(".nick/nick.conf"), "").unwrap();
        let db = Db::open(&root.join("nick.db")).unwrap();
        let p = db
            .insert_project(
                "auto_scrum",
                "alfa-projeto-com-um-nome-comprido-demais",
                dir.to_str().unwrap(),
            )
            .unwrap();
        db.insert_epic(p.id, "E-1", false, "Épico de título muito comprido")
            .unwrap();
        db.insert_ticket(
            p.id,
            "NS-10",
            false,
            "Título com ação, a\u{0303} e 🐈 漢 que não cabe",
            None,
        )
        .unwrap();
        let t11 = db
            .insert_ticket(
                p.id,
                "NS-11",
                false,
                "Outro titulo bem longo para ver as reticencias",
                None,
            )
            .unwrap();
        db.connection()
            .execute(
                "UPDATE tickets SET stage = 'tech_leader' WHERE id = ?1",
                [t11.id],
            )
            .unwrap();
        db.insert_ticket(p.id, "NS-12", false, "Curto", None)
            .unwrap();
        let agent = db
            .insert_agent(
                Owner::Ticket(t11.id),
                "tech_leader",
                "claude",
                "s-1",
                "alfa · Tech Leader · NS-11",
                "NS-11",
                None,
            )
            .unwrap();
        db.stop_agent(agent.id).unwrap();
        db.connection()
            .execute(
                "UPDATE agents SET opened_at = '2026-11-20T00:00:00Z' WHERE id = ?1",
                [agent.id],
            )
            .unwrap();
        f.app.refresh_tree();
        f.app.tree.open(MODULE);
        f.app.tree.open(NodeId::Project(p.id));
        f.app.tree.open(NodeId::Ticket(t11.id));
        f.app.refresh_tree();
        f.app.select(MODULE);
        f.app
            .set_marquee(crate::marquee::Marquee::fast(std::time::Instant::now()));
        f
    }

    /// The node of the row whose text starts with `start`.
    fn node_starting(app: &App, start: &str) -> NodeId {
        app.visible()
            .iter()
            .find(|row| marquee_text(app, row).starts_with(start))
            .unwrap_or_else(|| panic!("no row starts with {start:?}"))
            .id
    }

    /// The text of a row, after its prefix (what scrolls, D1).
    fn marquee_text(app: &App, row: &Visible) -> String {
        tree_row(app, row)
            .1
            .iter()
            .map(|s| s.content.to_string())
            .collect()
    }

    /// The screen row of `node` on the tree (the list starts right below the border).
    fn screen_row(app: &App, node: NodeId) -> u16 {
        let index = app.visible().iter().position(|row| row.id == node).unwrap();
        1 + u16::try_from(index).unwrap()
    }

    /// The cells of the row `y` from the column 1 to `last`, as the buffer has them: a wide
    /// grapheme then the blank cell it covers.
    fn row_cells(buffer: &Buffer, y: u16, last: u16) -> String {
        (1..=last)
            .map(|x| buffer[(x, y)].symbol().to_string())
            .collect()
    }

    /// `spans` as the buffer draws them in `cells` columns: each grapheme of width > 0 and a
    /// blank for each other column it takes, then blanks up to `cells`.
    fn as_cells(spans: &[Span<'static>], cells: usize) -> String {
        let mut out = String::new();
        let mut used = 0;
        for span in spans {
            for g in span.styled_graphemes(Style::default()) {
                let w = Span::raw(g.symbol).width();
                if w == 0 {
                    continue;
                }
                out.push_str(g.symbol);
                out.push_str(&" ".repeat(w - 1));
                used += w;
            }
        }
        out.push_str(&" ".repeat(cells.saturating_sub(used)));
        out
    }

    /// The row of `node` as `draw_tree` must draw it on a 40 column list (38 inside): the
    /// highlight symbol (or its blanks), the prefix, and its text `cut` to the room left.
    fn expected_row(
        app: &App,
        node: NodeId,
        cut: impl Fn(&[Span<'static>], usize) -> Vec<Span<'static>>,
    ) -> String {
        let row = app.visible().iter().find(|row| row.id == node).unwrap();
        let (prefix, text, _) = tree_row(app, row);
        let symbol = if node == app.selected() {
            HIGHLIGHT_SYMBOL.to_string()
        } else {
            " ".repeat(HIGHLIGHT_SYMBOL.len())
        };
        let room = 38 - HIGHLIGHT_SYMBOL.len() - prefix.chars().count();
        format!("{symbol}{prefix}{}", as_cells(&cut(&text, room), room))
    }

    /// Moves the marquee of `f` to the column `k` of the selected node (fast timing, from `t0`
    /// selected on the screen `area`) and draws it.
    fn draw_at_column(f: &mut Fixture, t0: std::time::Instant, k: usize, area: Rect) -> Buffer {
        use crate::marquee::FAST;
        let overflow = marquee_overflow(&f.app, area);
        let at = if k == 0 {
            t0
        } else {
            t0 + FAST.hold_start + FAST.step * u32::try_from(k).unwrap()
        };
        f.app.tick_marquee(at, overflow);
        render_at(&f.app, area.width, area.height, None)
    }

    #[test]
    fn a_long_row_not_selected_ends_in_an_ellipsis_before_the_border() {
        let f = with_long();
        let buffer = render(&f.app);
        let module = screen_row(&f.app, MODULE);
        let border = buffer[(LIST_WIDTH - 1, module)].symbol().to_string();
        for start in [
            "alfa-projeto",
            "E-1",
            "NS-10",
            "NS-11",
            "Tech Leader  parado",
        ] {
            let node = node_starting(&f.app, start);
            let y = screen_row(&f.app, node);
            assert_eq!(
                row_cells(&buffer, y, LIST_WIDTH - 2),
                expected_row(&f.app, node, marquee::ellipsize),
                "{start}:\n{}",
                text(&buffer)
            );
            assert_eq!(
                buffer[(LIST_WIDTH - 1, y)].symbol(),
                border,
                "{start}: the border in its place"
            );
        }
        // Byte by byte: the last column inside the border is the `…`, after 29 columns.
        let y = screen_row(&f.app, node_starting(&f.app, "NS-11"));
        assert_eq!(
            list_row(&buffer, y),
            "      ▾ NS-11  [Tech Leader]  Outro t…"
        );
        assert_eq!(buffer[(LIST_WIDTH - 2, y)].symbol(), "…");
        // Each part keeps its style: the color of the stage; the `…` has the style of the row.
        let (_, x) = find(&buffer, "[Tech Leader]").unwrap();
        assert_eq!(buffer[(x + 1, y)].fg, STAGE_BLUE);
        assert_eq!(buffer[(LIST_WIDTH - 2, y)].fg, Color::Reset);
        let agent = screen_row(&f.app, node_starting(&f.app, "Tech Leader  parado"));
        assert_eq!(
            list_row(&buffer, agent),
            "          Tech Leader  parado  Claude…"
        );
        let dim = |x: u16, y: u16| buffer[(x, y)].modifier.contains(Modifier::DIM);
        assert!(
            dim(LIST_WIDTH - 2, agent),
            "the `…` of a row not live: dimmed"
        );
        assert!(dim(12, agent));
        let project = screen_row(&f.app, node_starting(&f.app, "alfa-projeto"));
        assert_eq!(
            list_row(&buffer, project),
            "    ▾ ■ alfa-projeto-com-um-nome-comp…"
        );
    }

    #[test]
    fn the_selected_long_row_scrolls_without_an_ellipsis_and_its_prefix_stays() {
        use crate::marquee::FAST;
        let mut f = with_long();
        let area = Rect::new(0, 0, 100, 30);
        let node = node_starting(&f.app, "NS-11");
        f.app.select(node);
        let y = screen_row(&f.app, node);
        let text = marquee_text(&f.app, &f.app.visible()[usize::from(y - 1)]);
        assert_eq!(
            text,
            "NS-11  [Tech Leader]  Outro titulo bem longo para ver as reticencias"
        );
        // 68 columns, 30 of room after `> ` and `    ▾ `.
        assert_eq!(marquee_overflow(&f.app, area), 38);
        let t0 = std::time::Instant::now();
        let window = |k: usize| -> String { text.chars().skip(k).take(30).collect() };
        // At the start: still, with the start of the text and no `…`.
        let buffer = draw_at_column(&mut f, t0, 0, area);
        assert_eq!(
            row_cells(&buffer, y, 38),
            format!("> {}{}", "    ▾ ", window(0))
        );
        // Still while the hold lasts.
        f.app.tick_marquee(
            t0 + FAST.hold_start - std::time::Duration::from_millis(1),
            38,
        );
        let buffer = render_at(&f.app, 100, 30, None);
        assert_eq!(
            row_cells(&buffer, y, 38),
            format!("> {}{}", "    ▾ ", window(0))
        );
        for k in [1, 5, 20, 37, 38] {
            let buffer = draw_at_column(&mut f, t0, k, area);
            assert_eq!(
                row_cells(&buffer, y, 38),
                format!("> {}{}", "    ▾ ", window(k)),
                "column {k}"
            );
            assert!(!row_cells(&buffer, y, 38).contains('…'));
        }
        // At the end: the end of the text against the border.
        assert!(window(38).ends_with("reticencias"));
        // Back to the start at once after the hold at the end.
        let cycle = FAST.hold_start + FAST.step * 38 + FAST.hold_end;
        f.app.tick_marquee(t0 + cycle, 38);
        let buffer = render_at(&f.app, 100, 30, None);
        assert_eq!(
            row_cells(&buffer, y, 38),
            format!("> {}{}", "    ▾ ", window(0))
        );
    }

    #[test]
    fn a_short_row_is_drawn_as_before() {
        let mut f = with_long();
        let node = node_starting(&f.app, "NS-12");
        let y = screen_row(&f.app, node);
        let buffer = render(&f.app);
        assert_eq!(list_row(&buffer, y), "        NS-12  [Aberto]  Curto");
        f.app.select(node);
        let area = Rect::new(0, 0, 100, 30);
        assert_eq!(marquee_overflow(&f.app, area), 0);
        let t0 = std::time::Instant::now();
        for k in [0, 3, 50] {
            let buffer = draw_at_column(&mut f, t0, k, area);
            assert_eq!(list_row(&buffer, y), ">       NS-12  [Aberto]  Curto");
        }
        assert_eq!(
            f.app.next_wake(),
            f.app.mascot_wake(),
            "nothing to wake for"
        );
        // The module row, short too, as before.
        assert_eq!(list_row(&render(&f.app), 1), "  ▾ ◆ auto_scrum");
    }

    #[test]
    fn accents_and_wide_graphemes_never_move_the_border() {
        let mut f = with_long();
        let area = Rect::new(0, 0, 100, 30);
        let node = node_starting(&f.app, "NS-10");
        let y = screen_row(&f.app, node);
        let reference = render(&f.app);
        let edge = |b: &Buffer| -> Vec<String> {
            (LIST_WIDTH - 1..=LIST_WIDTH)
                .map(|x| b[(x, y)].symbol().to_string())
                .collect()
        };
        // Not selected: the `…`, and the border where it was.
        assert_eq!(
            row_cells(&reference, y, 38),
            expected_row(&f.app, node, marquee::ellipsize)
        );
        let border = edge(&reference);
        f.app.select(node);
        let overflow = marquee_overflow(&f.app, area);
        assert!(overflow > 0);
        let t0 = std::time::Instant::now();
        for k in 0..=overflow {
            let buffer = draw_at_column(&mut f, t0, k, area);
            assert_eq!(edge(&buffer), border, "column {k}");
            assert_eq!(
                row_cells(&buffer, y, 38),
                expected_row(&f.app, node, |text, room| marquee::window(text, k, room)),
                "column {k}"
            );
        }
    }

    #[test]
    fn marquee_overflow_is_what_the_drawing_cuts_at_every_width_with_and_without_the_cat() {
        use crate::marquee::FAST;
        // A ticket, and a project, whose prefix has its icon (NS-73: the count takes it).
        for (start, before_last, icon_prefix) in
            [("NS-11", "a", None), ("alfa-projeto", "i", Some("  ▾ ■ "))]
        {
            for (width, height) in [
                (50, 30),
                (60, 30),
                (78, 30),
                (100, 30),
                (140, 30),
                (100, 16),
                (50, 16),
            ] {
                let at_size = format!("{start} at {width}x{height}");
                let mut f = with_long();
                let node = node_starting(&f.app, start);
                f.app.select(node);
                let y = screen_row(&f.app, node);
                let area = Rect::new(0, 0, width, height);
                let list = layout(&f.app, area).list;
                let inner = Block::bordered().inner(list);
                assert_eq!(
                    mascot_area(inner).is_some(),
                    height == 30,
                    "{at_size}: the cat"
                );
                let overflow = marquee_overflow(&f.app, area);
                assert!(overflow > 0, "{at_size}");
                let last = inner.right() - 1;
                // The highlight symbol (or its blanks) and the prefix, from the first column.
                let row_start = |buffer: &Buffer, prefix: &str| -> String {
                    let cells = HIGHLIGHT_SYMBOL.len() + prefix.chars().count();
                    (inner.x..inner.x + u16::try_from(cells).unwrap())
                        .map(|x| buffer[(x, y)].symbol().to_string())
                        .collect()
                };
                let t0 = std::time::Instant::now();
                let draw = |f: &mut Fixture, k: usize| {
                    let at = t0 + FAST.hold_start + FAST.step * u32::try_from(k).unwrap();
                    f.app.tick_marquee(at, overflow);
                    render_at(&f.app, width, height, None)
                };
                f.app.tick_marquee(t0, overflow);
                // At the end (offset = overflow) the last letter is against the border; one
                // column before, the one before it.
                let buffer = draw(&mut f, overflow);
                assert_eq!(buffer[(last, y)].symbol(), "s", "{at_size}");
                if let Some(prefix) = icon_prefix {
                    assert_eq!(
                        row_start(&buffer, prefix),
                        format!("{HIGHLIGHT_SYMBOL}{prefix}"),
                        "{at_size}: the icon in place"
                    );
                }
                let buffer = draw(&mut f, overflow - 1);
                assert_eq!(buffer[(last, y)].symbol(), before_last, "{at_size}");
                // Not selected: the `…` in the last column inside.
                f.app.select(MODULE);
                let buffer = render_at(&f.app, width, height, None);
                assert_eq!(buffer[(last, y)].symbol(), "…", "{at_size}");
                if let Some(prefix) = icon_prefix {
                    assert_eq!(
                        row_start(&buffer, prefix),
                        format!("  {prefix}"),
                        "{at_size}: the icon in place"
                    );
                }
            }
        }
    }

    #[test]
    fn epic_ticket_and_agent_rows_have_no_icon_and_no_bold() {
        let f = with_long();
        let buffer = render(&f.app);
        for start in ["E-1", "NS-10", "NS-11", "NS-12", "Tech Leader  parado"] {
            let node = node_starting(&f.app, start);
            let row = f.app.visible().iter().find(|row| row.id == node).unwrap();
            let arrow = match (row.expandable, row.open) {
                (true, true) => "▾ ",
                (true, false) => "▸ ",
                (false, _) => "  ",
            };
            // The prefix of before: the indent and the arrow, no icon.
            assert_eq!(
                tree_row(&f.app, row).0,
                format!("{}{arrow}", "  ".repeat(usize::from(row.depth))),
                "{start}"
            );
            let y = screen_row(&f.app, node);
            let cells = list_row(&buffer, y);
            assert!(
                !cells.contains(MODULE_ICON) && !cells.contains(PROJECT_ICON),
                "{start}: {cells:?}"
            );
            // Bold only on the `[épico]` of the epic, as before.
            let bold: String = (1..LIST_WIDTH - 1)
                .filter(|&x| buffer[(x, y)].modifier.contains(Modifier::BOLD))
                .map(|x| buffer[(x, y)].symbol().to_string())
                .collect();
            let expected = if start == "E-1" { "[épico]" } else { "" };
            assert_eq!(bold, expected, "{start}: the bold cells");
        }
        let y = screen_row(&f.app, node_starting(&f.app, "NS-11"));
        assert_eq!(
            list_row(&buffer, y),
            "      ▾ NS-11  [Tech Leader]  Outro t…"
        );
    }

    #[test]
    fn the_icon_stays_while_a_long_project_name_scrolls() {
        let mut f = with_long();
        let area = Rect::new(0, 0, 100, 30);
        let node = node_starting(&f.app, "alfa-projeto");
        f.app.select(node);
        let y = screen_row(&f.app, node);
        let text = marquee_text(&f.app, &f.app.visible()[usize::from(y - 1)]);
        assert_eq!(text, "alfa-projeto-com-um-nome-comprido-demais");
        // The icon is in the prefix (D1): the room is 38 - `> ` - `  ▾ ■ ` = 30.
        let prefix = "  ▾ ■ ";
        let room = 30;
        let overflow = text.chars().count() - room;
        assert_eq!(marquee_overflow(&f.app, area), overflow);
        let t0 = std::time::Instant::now();
        let window = |k: usize| -> String { text.chars().skip(k).take(room).collect() };
        for k in [0, 1, overflow / 2, overflow] {
            let buffer = draw_at_column(&mut f, t0, k, area);
            let cells = row_cells(&buffer, y, 38);
            assert_eq!(cells, format!("> {prefix}{}", window(k)), "column {k}");
            assert!(!cells.contains('…'), "column {k}");
        }
        // At the end: the last letter of the name against the border.
        assert!(window(overflow).ends_with("demais"));
    }

    #[test]
    fn marquee_overflow_is_0_on_the_settings_and_without_a_selected_row() {
        let mut f = with_long();
        let area = Rect::new(0, 0, 100, 30);
        f.app.select(node_starting(&f.app, "NS-11"));
        assert_eq!(marquee_overflow(&f.app, area), 38);
        f.app.screen = Screen::Settings;
        assert_eq!(marquee_overflow(&f.app, area), 0);
        f.app.screen = Screen::Tree;
        f.app.select(MODULE);
        assert_eq!(marquee_overflow(&f.app, area), 0, "a short row");
    }

    #[test]
    fn the_marquee_resizes_no_terminal() {
        let (mut f, root) = with_running(&["proj", "fora"]);
        let db = Db::open(&root.join("nick.db")).unwrap();
        db.connection()
            .execute(
                "UPDATE tickets SET title = 'Um título bem comprido que não cabe na árvore'",
                [],
            )
            .unwrap();
        f.app.refresh_tree();
        let ticket = node_starting(&f.app, "NS-1");
        f.app.select(ticket);
        f.app.focus = Focus::List;
        f.app
            .set_marquee(crate::marquee::Marquee::fast(std::time::Instant::now()));
        for (width, height) in [(100, 30), (50, 30), (140, 40)] {
            let area = Rect::new(0, 0, width, height);
            let before = (
                layout(&f.app, area),
                f.app
                    .agents()
                    .iter()
                    .map(|a| agent_area(&f.app, area, a))
                    .collect::<Vec<_>>(),
            );
            let overflow = marquee_overflow(&f.app, area);
            assert!(overflow > 0, "{width}x{height}");
            let t0 = std::time::Instant::now();
            for k in 0..=overflow + 3 {
                draw_at_column(&mut f, t0, k, area);
                let now = (
                    layout(&f.app, area),
                    f.app
                        .agents()
                        .iter()
                        .map(|a| agent_area(&f.app, area, a))
                        .collect::<Vec<_>>(),
                );
                assert_eq!(now, before, "{width}x{height}, column {k}");
            }
        }
    }

    // ---- NS-61: the stage Rejeitado ----

    /// A change to Rejeitado with its reason.
    fn rejection(from: &str, reason: &str, at: &str) -> StageChangeRow {
        StageChangeRow {
            reason: Some(reason.into()),
            ..change(from, "rejected", at)
        }
    }

    #[test]
    fn the_mark_and_the_color_of_rejeitado() {
        assert_eq!(STAGE_GRAY, Color::DarkGray);
        assert_eq!(stage_color(TicketStage::Rejected), STAGE_GRAY);
        for brackets in [true, false] {
            let span = stage_span("rejected", brackets);
            assert_eq!(span.content, "[✗ Rejeitado]", "always with the mark");
            assert_eq!(span.style.fg, Some(STAGE_GRAY));
        }
        assert_eq!(stage_mark("rejected").content, "[✗ Rejeitado]");
        // The six of before keep their marks.
        assert_eq!(stage_span("done", false).content, "[✓ Concluído]");
        assert_eq!(stage_span("review", false).content, "Review");
        assert_eq!(stage_mark("review").content, "[Review]");
    }

    #[test]
    fn the_label_of_a_rejected_ticket_is_gray_and_dimmed_when_hidden() {
        let (spans, style) = ticket_spans(&staged(4, "NS-4", "Quatro", "rejected", false));
        let text: String = spans.iter().map(|span| span.content.as_ref()).collect();
        assert_eq!(text, "NS-4  [✗ Rejeitado]  Quatro");
        assert_eq!(style.fg, Some(STAGE_GRAY), "the whole label");
        assert!(!style.add_modifier.contains(Modifier::DIM));
        let mut hidden = staged(4, "NS-4", "Quatro", "rejected", true);
        hidden.is_provisional = true;
        let (spans, style) = ticket_spans(&hidden);
        let text: String = spans.iter().map(|span| span.content.as_ref()).collect();
        assert_eq!(text, "NS-4  [✗ Rejeitado]  Quatro  [provisório]  [oculto]");
        assert_eq!(style.fg, Some(STAGE_GRAY));
        assert!(
            style.add_modifier.contains(Modifier::DIM),
            "gray and dimmed"
        );
        // Another stage: the label with no color, as before.
        let (_, style) = ticket_spans(&staged(4, "NS-4", "Quatro", "review", false));
        assert_eq!(style.fg, None);
    }

    #[test]
    fn a_rejected_ticket_is_gray_with_its_mark_on_the_tree_and_on_the_panel() {
        let (mut f, root) = with_tree();
        let db = Db::open(&root.join("nick.db")).unwrap();
        let NodeId::Ticket(id) = tnode(&f.app, "NS-1") else {
            unreachable!()
        };
        db.connection()
            .execute("UPDATE tickets SET stage = 'rejected' WHERE id = ?1", [id])
            .unwrap();
        // NS-1 not selected: its row, whole, in gray.
        f.app.select(tnode(&f.app, "NS-2"));
        f.app.refresh_tree();
        let buffer = render_at(&f.app, 140, 30, None);
        let row = "NS-1  [✗ Rejeitado]  Um";
        let (y, x) = find(&buffer, row).unwrap();
        for i in 0..row.chars().count() as u16 {
            assert_eq!(buffer[(x + i, y)].fg, STAGE_GRAY, "column {i} of the row");
        }
        // Selected: still gray; the panel says the mark, gray.
        f.app.select(NodeId::Ticket(id));
        f.app.refresh_tree();
        let buffer = render_at(&f.app, 140, 30, None);
        let (y, x) = find(&buffer, row).unwrap();
        assert_eq!(buffer[(x, y)].fg, STAGE_GRAY, "the ID");
        let (y, x) = find(&buffer, "Etapa atual: [✗ Rejeitado]").unwrap();
        assert_eq!(buffer[(x + 13, y)].fg, STAGE_GRAY);
        assert_eq!(buffer[(x, y)].fg, Color::Reset);
    }

    #[test]
    fn the_gray_of_a_rejected_ticket_holds_on_the_ellipsis_and_on_the_scrolling_row() {
        let (mut f, root) = with_tree();
        let db = Db::open(&root.join("nick.db")).unwrap();
        let NodeId::Ticket(id) = tnode(&f.app, "NS-1") else {
            unreachable!()
        };
        db.connection()
            .execute(
                "UPDATE tickets SET stage = 'rejected', title = ?2 WHERE id = ?1",
                rusqlite::params![id, "Um título bem longo que não cabe na coluna da árvore"],
            )
            .unwrap();
        // Not selected, at 40 columns: cut with the ellipsis, the ellipsis gray too.
        f.app.select(tnode(&f.app, "NS-2"));
        f.app.refresh_tree();
        let buffer = render_at(&f.app, 60, 30, None);
        let (y, x) = find(&buffer, "NS-1  [✗ Rejeitado]").unwrap();
        let end = (x..buffer.area.width)
            .find(|c| buffer[(*c, y)].symbol() == "…")
            .expect("the ellipsis");
        for c in x..=end {
            assert_eq!(buffer[(c, y)].fg, STAGE_GRAY, "column {c}");
        }
        // Selected, scrolled: the window keeps the gray.
        f.app.select(NodeId::Ticket(id));
        f.app.refresh_tree();
        let area = Rect::new(0, 0, 60, 30);
        let overflow = marquee_overflow(&f.app, area);
        assert!(overflow > 0, "it scrolls");
        let t0 = std::time::Instant::now();
        f.app.set_marquee(crate::marquee::Marquee::fast(t0));
        f.app.tick_marquee(t0, overflow);
        let buffer = draw_at_column(&mut f, t0, overflow, area);
        let (y, x) = find(&buffer, "da árvore").unwrap_or_else(|| panic!("{}", text(&buffer)));
        for c in x..x + 9 {
            assert_eq!(buffer[(c, y)].fg, STAGE_GRAY, "column {c}");
        }
    }

    #[test]
    fn the_history_shows_the_reason_of_a_rejection_on_the_line_below() {
        let (mut f, _) = with_tree();
        f.app.select(tnode(&f.app, "NS-1"));
        f.app.refresh_tree();
        let detail = f.app.ticket_detail.as_mut().unwrap();
        detail.changes = vec![
            rejection("tech_leader", "fora do escopo\u{7}", "2026-11-21T10:19:00Z"),
            change("rejected", "development", "2026-11-21T10:20:00Z"),
        ];
        let buffer = render_at(&f.app, 140, 30, None);
        let (first, x) = find(
            &buffer,
            "  2026-11-21 10:19 UTC  Tech Leader → Rejeitado  (operador)",
        )
        .unwrap();
        let (motivo, mx) = find(&buffer, "    Motivo: fora do escopo?").unwrap();
        assert_eq!((motivo, mx), (first + 1, x), "right below, indented");
        let (second, _) = find(
            &buffer,
            "  2026-11-21 10:20 UTC  Rejeitado → Dev  (operador)",
        )
        .unwrap();
        assert_eq!(second, first + 2);
        assert_eq!(
            text(&buffer).matches("Motivo:").count(),
            1,
            "only the rejection has a reason"
        );
    }

    #[test]
    fn a_long_history_with_reasons_counts_rows_and_fits_the_area() {
        let (mut f, _) = with_tree();
        f.app.select(tnode(&f.app, "NS-1"));
        f.app.refresh_tree();
        f.app.ticket_detail.as_mut().unwrap().changes = (0..40)
            .map(|i| {
                let at = format!("2026-11-19T10:{i:02}:00Z");
                if i % 2 == 0 {
                    rejection("po", &format!("motivo {i}"), &at)
                } else {
                    change("rejected", "po", &at)
                }
            })
            .collect();
        for height in [30, 20, 14] {
            let buffer = render_at(&f.app, 140, height, None);
            assert_has(&buffer, "2026-11-19 10:39 UTC  Rejeitado → PO");
            let shown = text(&buffer).matches("2026-11-19 10:").count();
            assert_has(&buffer, &format!("(+{} mudanças mais antigas)", 40 - shown));
            // Every change shown with its reason: no line of a reason without its change.
            let reasons = text(&buffer).matches("Motivo: motivo").count();
            let rejections = text(&buffer).matches("→ Rejeitado").count();
            assert_eq!(reasons, rejections, "height {height}");
            // Nothing past the bottom of the panel (above its border).
            let (bottom, _) = find(&buffer, "10:39").unwrap();
            let border = (bottom + 1..height)
                .find(|y| buffer[(41, *y)].symbol() == "─" || buffer[(41, *y)].symbol() == "━")
                .expect("the bottom border below the newest");
            assert!(border > bottom, "height {height}");
        }
    }

    #[test]
    fn the_dialogs_of_the_rejection() {
        let mut f = fixture();
        let t = staged(1, "NS-12", "Título do ticket", "development", false);
        f.app.dialog = Some(Dialog::ChooseTicketStage {
            ticket: t.clone(),
            index: 6,
        });
        let buffer = render(&f.app);
        assert_has(&buffer, "> Rejeitado");
        assert_has(&buffer, "  Concluído");
        f.app.dialog = Some(Dialog::ChooseTicketStage {
            ticket: staged(1, "NS-12", "Título do ticket", "rejected", false),
            index: 6,
        });
        assert_has(&render(&f.app), "> Rejeitado (atual)");
        f.app.dialog = Some(Dialog::RejectReason {
            ticket: t.clone(),
            input: "fora".into(),
        });
        let buffer = render(&f.app);
        assert_has(&buffer, " Rejeitar ticket ");
        assert_has(&buffer, "Ticket NS-12 — Título do ticket");
        assert_has(&buffer, "Motivo da rejeição (até 120 caracteres):");
        assert_has(&buffer, "fora");
        assert_eq!(last_line(&buffer).trim(), "Enter confirmar · Esc cancelar");
        f.app.dialog = Some(Dialog::ConfirmStageChange {
            ticket: t.clone(),
            to: TicketStage::Rejected,
            reason: Some("fora do escopo".into()),
            live: Vec::new(),
        });
        let buffer = render(&f.app);
        assert_has(&buffer, " Rejeitar ticket ");
        assert!(
            flat(&buffer)
                .contains("Rejeitar o ticket NS-12 (de Dev)? Motivo: fora do escopo (s/N)"),
            "{}",
            flat(&buffer)
        );
        assert!(!flat(&buffer).contains("Aviso:"));
        assert_eq!(
            last_line(&buffer).trim(),
            "s rejeitar · qualquer outra tecla cancela"
        );
        f.app.dialog = Some(Dialog::ConfirmStageChange {
            ticket: t.clone(),
            to: TicketStage::Rejected,
            reason: Some("fora do escopo".into()),
            live: vec![(7, "proj · Dev · NS-12".into())],
        });
        assert!(
            flat(&render(&f.app)).contains("Aviso: o agente proj · Dev · NS-12 será encerrado."),
            "{}",
            flat(&render(&f.app))
        );
        f.app.dialog = Some(Dialog::ConfirmStageChange {
            ticket: t,
            to: TicketStage::Rejected,
            reason: Some("fora do escopo".into()),
            live: vec![
                (7, "proj · Dev · NS-12".into()),
                (8, "proj · PO · NS-12".into()),
            ],
        });
        assert!(
            flat(&render(&f.app)).contains(
                "Aviso: 2 agentes vivos deste ticket serão encerrados: proj · Dev · NS-12, \
                 proj · PO · NS-12."
            ),
            "{}",
            flat(&render(&f.app))
        );
    }

    #[test]
    fn the_dialog_of_the_stages_fits_its_seven_rows_in_a_short_terminal() {
        let mut f = fixture();
        let t = staged(1, "NS-12", "Título do ticket", "development", false);
        f.app.dialog = Some(Dialog::ChooseTicketStage {
            ticket: t,
            index: 6,
        });
        // The lines of the dialog: the ticket, a blank, the question and the seven stages.
        for height in [24, 20, 16] {
            let buffer = render_at(&f.app, 80, height, None);
            for stage in TicketStage::ALL {
                assert!(
                    find(&buffer, stage.label()).is_some(),
                    "{} at {height} rows",
                    stage.label()
                );
            }
        }
    }

    /// NS-59: the hint of the panel of an agent not live cites keys of the tree out of the help
    /// (an exception of the table, docs/regras/tui.md). Each key it cites does, on the places of that
    /// state, the command its text says, by `bindings::BINDINGS`: a key changed in the table
    /// breaks this test, and the panel can't say an old key. The hints without a key cite none.
    #[test]
    fn the_keys_of_the_agent_panel_are_the_ones_of_the_table() {
        use crate::bindings::{self, Command, Query};
        use crate::keys::Shortcut;
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        // The state of the agent, the places of that state, and the keys of its hint.
        type Case = (
            Option<AgentState>,
            &'static [Place],
            &'static [(char, Command)],
        );
        let cases: [Case; 4] = [
            (
                Some(AgentState::Stopped),
                &[Place::StoppedAgent, Place::StoppedAgentInJail],
                &[('r', Command::ResumeAgent), ('o', Command::ArchiveAgent)],
            ),
            (
                Some(AgentState::Archived),
                &[Place::ArchivedAgent],
                &[('o', Command::ArchiveAgent)],
            ),
            (Some(AgentState::Active), &[Place::ElsewhereAgent], &[]),
            (None, &[Place::ElsewhereAgent], &[]),
        ];
        for (state, places, expected) in cases {
            let hint = agent_panel_hint(state);
            // An item with a key is "<letter> <text>".
            let keys: Vec<char> = hint
                .split(" · ")
                .filter_map(|item| {
                    let mut chars = item.chars();
                    match (chars.next(), chars.next()) {
                        (Some(key), Some(' ')) if key.is_ascii_lowercase() => Some(key),
                        _ => None,
                    }
                })
                .collect();
            let wanted: Vec<char> = expected.iter().map(|(key, _)| *key).collect();
            assert_eq!(keys, wanted, "{state:?}: {hint}");
            for place in places {
                for (key, command) in expected {
                    let event = KeyEvent::new(KeyCode::Char(*key), KeyModifiers::NONE);
                    assert_eq!(
                        bindings::command(Query::Place(*place), &event, &Shortcut::DEFAULT),
                        Some(*command),
                        "{place:?} {key}: {hint}"
                    );
                }
            }
        }
    }
    #[test]
    fn variants_draw_at_both_widths() {
        let mut f = fixture();
        let conf = b"ENGINE=\"claude\"\nSTAGES=\"development\"\nMODEL=\"abc\"\nEFFORT=\"low\"\nALTERNATE=\"true\"\n";
        let v = crate::variants::parse("fast", conf, Default::default()).unwrap();
        for drawn in [0, 1] {
            f.app.dialog = Some(Dialog::VariantDraw {
                form: Box::new(Dialog::StageForm {
                    variant: Default::default(),
                    suggestion: None,
                    project: "/p".into(),
                    holder: (&ticket(1, "NS-1", "t", false, false)).into(),
                    precheck: precheck(false),
                    kind: StageType::Development,
                    engine: crate::agents::Engine::Claude,
                    values: vec![],
                    focus: 0,
                    plan_missing: false,
                }),
                candidates: vec![v.clone()],
                drawn,
                index: 0,
            });
            for width in [40, 80] {
                let screen = text(&render_sized(&f.app, width, 24));
                println!("sorteio {width}\n{screen}");
                assert!(screen.contains("Teste de variantes"));
                assert!(screen.contains(if drawn == 0 { "Continuar" } else { "Recusar" }));
            }
        }
    }
    #[test]
    fn stage_settings_preserve_the_jail_warning() {
        let (mut f, _) = with_running(&["proj"]);
        let id = f.app.shown_agent().unwrap().id;
        let warning = format!("{OFF_JAIL}.").replace(' ', "");
        for model in ["gpt-6.3-astra".into(), "m".repeat(80)] {
            f.app.run_settings.insert(
                id,
                crate::variants::Applied {
                    model,
                    effort: "high".into(),
                },
            );
            for width in [40, 120] {
                let area = Rect::new(0, 0, width, 30);
                f.app.agents[0].jail = true;
                let terminal = layout(&f.app, area).terminal;
                f.app.agents[0].jail = false;
                assert_eq!(layout(&f.app, area).terminal, terminal);
                assert!(terminal.height > 0);
                let buffer = render_sized(&f.app, width, 30);
                println!("{}", text(&buffer));
                let header = layout(&f.app, area).header;
                let panel: String = header
                    .rows()
                    .flat_map(|row| (row.left()..row.right()).map(move |x| (x, row.y)))
                    .map(|pos| buffer[pos].symbol())
                    .filter(|s| *s != " ")
                    .collect();
                assert!(panel.contains(&warning), "{panel}");
                if width == 120 {
                    assert!(panel.contains(&format!(
                        "modelo{}·esforçohigh",
                        f.app.run_settings[&id].model
                    )));
                }
            }
        }
    }

    #[test]
    fn stage_settings_panels() {
        for width in [40, 80] {
            let (mut f, _) = with_tree();
            let id = f.app.owner_agents.values().flatten().next().unwrap().id;
            f.app.select(NodeId::Agent(id));
            assert_has(&render_sized(&f.app, width, 40), "registro");
            f.app.run_settings.insert(id, Default::default());
            let b = render_sized(&f.app, width, 40);
            println!("{}", text(&b));
            assert_has(&b, "Modelo:");
            assert_has(&b, "Esforço:");
            assert_has(&b, "padrão");
            let model = "m".repeat(80);
            f.app.run_settings.get_mut(&id).unwrap().model = model.clone();
            let stopped = render_sized(&f.app, width, 40);
            println!("{}", text(&stopped));
            assert!(panel_text(&stopped).contains(&format!("Modelo:{model}Esforço:")));
            let (mut f, _) = with_running(&["proj"]);
            let id = f.app.shown_agent().unwrap().id;
            f.app.run_settings.insert(
                id,
                crate::variants::Applied {
                    model: "m".repeat(80),
                    effort: "high".into(),
                },
            );
            let areas = layout(&f.app, Rect::new(0, 0, width, 30));
            assert!(areas.terminal.height > 0);
            println!("{}", text(&render_sized(&f.app, width, 30)));
        }
    }
    #[test]
    fn variants_reports_at_both_widths() {
        use crate::variants::{Comparison, Interval, Section, Summary, Verdict};
        for width in [40, 80] {
            let mut f = fixture();
            f.app.select(NodeId::Project(1));
            f.app.dialog = Some(Dialog::Usage { scroll: 0 });
            assert!(!text(&render_sized(&f.app, width, 50)).contains("Variantes"));
            let summary = Summary {
                n: 5,
                ticket: Some(24000000.),
                stage: Some(14000000.),
                rounds: Some(2.),
                severity: Some([0.3, 0.2, 0.]),
                interventions: Some(1.),
                reopened: Some(0.),
                ..Default::default()
            };
            let ratio = Interval {
                point: 0.77,
                low: 0.58,
                high: 1.04,
            };
            let key = ("development".to_string(), "claude".to_string());
            f.app.usage.variants.sections.insert(
                key.clone(),
                Section {
                    baseline: Summary {
                        n: 3,
                        ..summary.clone()
                    },
                    groups: vec![Comparison {
                        name: "fast · abcdef12".into(),
                        summary,
                        ticket: Some(ratio),
                        stage: None,
                        draws: 7,
                        refused: 2,
                        decision: (Verdict::More, "Amostra pequena."),
                    }],
                },
            );
            let b = render_sized(&f.app, width, 52);
            println!("Projeto {width}\n{}", text(&b));
            for word in [
                "Variantes",
                "fast",
                "amostra pequena",
                "sem dados",
                "Veredito",
                "testar mais",
                "muitas recusas",
                "0,77",
                "90%",
                "alta",
                "reaberturas",
                "intervenções",
            ] {
                assert_has(&b, word);
            }
            for node in [NodeId::Ticket(1), NodeId::Agent(1)] {
                f.app.select(node);
                f.app.dialog = Some(Dialog::Usage { scroll: 0 });
                f.app
                    .usage
                    .variants
                    .labels
                    .insert(key.clone(), "misto".into());
                let b = render_sized(&f.app, width, 25);
                println!("{node:?} {width}\n{}", text(&b));
                assert_has(&b, "Variante: misto");
            }
            let (mut f, _) = with_running(&["proj"]);
            let id = f.app.shown_agent().unwrap().id;
            f.app.variant_labels.insert(id, "fast".into());
            let b = render_sized(&f.app, width, 30);
            println!("Cabeçalho {width}\n{}", text(&b));
            assert_has(&b, "Variante:");
            let (mut f, _) = with_tree();
            let id = f.app.owner_agents.values().flatten().next().unwrap().id;
            f.app.select(NodeId::Agent(id));
            f.app.variant_labels.insert(id, "fast".into());
            let b = render_sized(&f.app, width, 30);
            println!("Painel {width}\n{}", text(&b));
            assert_has(&b, "Variante:");
        }
    }

    // ---- the suite before a Review (NS-96) ----

    use crate::checks::{self, CheckOutcome, CheckResult, RunOutcome};
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use std::time::Duration;

    fn jail_policy(enabled: bool) -> checks::JailPolicy {
        checks::JailPolicy {
            enabled,
            ..checks::JailPolicy::default()
        }
    }

    /// `with_tree` with the suite of NS-1 running, in the `jail` or out of it, and its job.
    fn with_running_suite(jail: bool) -> (Fixture, checks::Job) {
        let (mut f, _) = with_tree();
        f.app = f.app.with_suite_reader(Box::new(move |_| {
            Ok(checks::Suite {
                checks: checks::parse(b"cargo test; npm test")?,
                timeout: Duration::from_secs(1800),
                invalid_timeout: false,
                jail: jail_policy(jail),
                venv: None,
            })
        }));
        f.app.select(tnode(&f.app, "NS-1"));
        press(&mut f, 's');
        let job = f.app.take_check_job().expect("a suite");
        (f, job)
    }

    fn press(f: &mut Fixture, c: char) {
        f.app
            .handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }

    /// The first command failed and the second passed, or the run ended as `outcome`.
    fn end_suite(f: &mut Fixture, run: i64, outcome: RunOutcome) {
        for (position, command, result, code) in [
            (1, "cargo test", CheckOutcome::Failed, 101),
            (2, "npm test", CheckOutcome::Passed, 0),
        ] {
            f.app.check_event(checks::Event::Step {
                run,
                result: CheckResult {
                    position,
                    command: command.into(),
                    outcome: result,
                    exit_code: Some(code),
                    duration: Some(Duration::from_secs(100)),
                    logged: true,
                    truncated: false,
                },
                output_path: Some("x.log".into()),
            });
        }
        f.app.check_event(checks::Event::Done {
            run,
            outcome,
            duration: Duration::from_secs(200),
            after: checks::After::Same,
            error: None,
        });
    }

    fn suite_label(f: &Fixture) -> String {
        let row = *f
            .app
            .visible()
            .iter()
            .find(|row| matches!(row.id, NodeId::ReviewChecks(_)))
            .expect("the node of the suite");
        marquee_text(&f.app, &row)
    }

    #[test]
    fn a_running_suite_shows_the_command_the_jail_and_the_end_of_the_output() {
        let (mut f, job) = with_running_suite(true);
        let label = suite_label(&f);
        assert!(
            label.starts_with("Review · suíte rodando 1 de 2 · "),
            "{label}"
        );
        assert!(label.ends_with(" · na jail"), "{label}");
        f.app.check_event(checks::Event::Started {
            run: job.run,
            position: 2,
        });
        for i in 1..=200 {
            checks::lock(&job.tail).push(format!("linha {i}\n").as_bytes());
        }
        checks::lock(&job.tail).push(format!("{}\x1b[31mfim\n", "x".repeat(300)).as_bytes());
        let buffer = render_at(&f.app, 140, 30, None);
        assert_has(&buffer, " Suíte antes do Review ");
        assert_has(&buffer, "Suíte: rodando 2 de 2 · ");
        assert_has(&buffer, " · prazo 30 min");
        assert_has(&buffer, "Jail: na jail");
        assert_has(&buffer, "Rodando agora: npm test");
        assert_has(&buffer, "linha 200");
        assert_has(&buffer, "xxx…");
        assert!(find(&buffer, "linha 1\n").is_none());
        assert!(help_text(&f.app).contains("x cancelar suíte"));
        // Any size draws, and the output never takes the place of the state.
        for (width, height) in [(20, 6), (40, 12), (80, 24)] {
            render_at(&f.app, width, height, None);
        }
        press(&mut f, 'x');
        let buffer = render_at(&f.app, 140, 30, None);
        assert_has(&buffer, "Cancelar a suíte do NS-1? O Review não abre");
    }

    /// The venv has its own row, with the state and the jail: whatever the title, the commands and
    /// the results, in 80×24 and in 40 columns too. Without one, nothing of it.
    #[test]
    fn the_panel_of_a_suite_says_its_venv() {
        for (venv, row) in [
            (Some(checks::Venv::Hidden), "Venv: .venv/"),
            (Some(checks::Venv::Plain), "Venv: venv/"),
            (None, ""),
        ] {
            for (width, height, jail) in [(140, 30, true), (80, 24, false), (40, 24, true)] {
                let (mut f, root) = with_tree();
                Db::open(&root.join("nick.db"))
                    .unwrap()
                    .connection()
                    .execute("UPDATE tickets SET title = ?1", ["0".repeat(400)])
                    .unwrap();
                f.app = f.app.with_suite_reader(Box::new(move |_| {
                    let commands: Vec<String> = (1..=25).map(|i| format!("cmd{i:02}")).collect();
                    Ok(checks::Suite {
                        checks: checks::parse(commands.join(";").as_bytes())?,
                        timeout: Duration::from_secs(1800),
                        invalid_timeout: false,
                        jail: jail_policy(jail),
                        venv,
                    })
                }));
                f.app.refresh_tree();
                f.app.select(tnode(&f.app, "NS-1"));
                press(&mut f, 's');
                let job = f.app.take_check_job().expect("a suite");
                for position in 1..=24 {
                    f.app.check_event(checks::Event::Step {
                        run: job.run,
                        result: CheckResult {
                            position,
                            command: format!("cmd{position:02}"),
                            outcome: CheckOutcome::Failed,
                            exit_code: Some(1),
                            duration: Some(Duration::from_secs(1)),
                            logged: true,
                            truncated: false,
                        },
                        output_path: Some("x.log".into()),
                    });
                }
                checks::lock(&job.tail).push(b"SAIDA\n");
                let buffer = render_at(&f.app, width, height, None);
                let shown = text(&buffer);
                if venv.is_none() {
                    assert!(!shown.to_lowercase().contains("venv"), "{shown}");
                } else {
                    assert_has(&buffer, row);
                }
                for part in ["Suíte: rodando", "Jail: ", "Rodando agora", "SAIDA"] {
                    assert_has(&buffer, part);
                }
                f.app.check_event(checks::Event::Done {
                    run: job.run,
                    outcome: RunOutcome::Failed,
                    duration: Duration::from_secs(200),
                    after: checks::After::Same,
                    error: None,
                });
                let shown = panel_text(&render_at(&f.app, 140, 60, None));
                let said = row.replace("Venv: ", "venvdoprojeto:");
                assert_eq!(
                    shown.contains("venv"),
                    venv.is_some(),
                    "after it too: {shown}"
                );
                assert!(shown.contains(&said), "{said}: {shown}");
            }
        }
    }

    /// Out of the jail: in words, and in red.
    #[test]
    fn a_suite_out_of_the_jail_is_marked() {
        let (f, _job) = with_running_suite(false);
        let label = suite_label(&f);
        assert!(label.ends_with(" s [FORA DA JAIL]"), "{label}");
        let buffer = render_at(&f.app, 140, 30, None);
        let (y, x) = find(&buffer, "Jail: FORA DA JAIL").unwrap();
        assert_eq!(buffer[(x, y)].fg, Color::Red);
    }

    #[test]
    fn an_ended_suite_shows_the_results_the_logs_and_the_keys() {
        for (outcome, state, keys) in [
            (
                RunOutcome::Failed,
                "falhou (1 de 2) · escolha",
                "g seguir para o Review · b devolver ao Dev · x descartar",
            ),
            (
                RunOutcome::TimedOut,
                "travada · escolha",
                "g seguir para o Review · b devolver ao Dev · x descartar",
            ),
        ] {
            let (mut f, job) = with_running_suite(true);
            end_suite(&mut f, job.run, outcome);
            assert_eq!(suite_label(&f), format!("Review · suíte {state}"));
            let buffer = render_at(&f.app, 140, 30, None);
            assert_has(
                &buffer,
                "1. cargo test — falhou, código de saída 101 (1 min 40 s)",
            );
            assert_has(
                &buffer,
                &format!("log: .nick/docs/NS-1/suite/{}-1.log", job.run),
            );
            assert_has(&buffer, "2. npm test — passou (1 min 40 s)");
            assert!(!text(&buffer).contains("-2.log"), "a pass has no log line");
            assert_has(&buffer, keys);
            // The panel of the ticket: its last suite.
            f.app.select(tnode(&f.app, "NS-1"));
            f.app.refresh_tree();
            let buffer = render_at(&f.app, 140, 30, None);
            let label = checks::state_label(outcome, false);
            assert_has(&buffer, &format!("Suíte: {label} · 3 min 20 s · "));
        }
    }

    /// A long suite in 80×24: while it runs, the command of now and its output stay on the panel
    /// whatever the results before it, which say how many are out; at its end, every result and
    /// every log is reached with PgDn, with the state and the keys always there.
    #[test]
    fn a_long_suite_never_hides_the_output_nor_the_logs() {
        let (mut f, _) = with_tree();
        f.app = f.app.with_suite_reader(Box::new(|_| {
            let commands: Vec<String> = (1..=25).map(|i| format!("cmd{i:02}")).collect();
            Ok(checks::Suite {
                checks: checks::parse(commands.join(";").as_bytes())?,
                timeout: Duration::from_secs(1800),
                invalid_timeout: false,
                jail: jail_policy(true),
                venv: None,
            })
        }));
        f.app.select(tnode(&f.app, "NS-1"));
        press(&mut f, 's');
        let job = f.app.take_check_job().expect("a suite");
        let step = |f: &mut Fixture, position: usize, outcome: CheckOutcome| {
            f.app.check_event(checks::Event::Step {
                run: job.run,
                result: CheckResult {
                    position,
                    command: format!("cmd{position:02}"),
                    outcome,
                    exit_code: Some(i32::from(outcome == CheckOutcome::Failed)),
                    duration: Some(Duration::from_secs(1)),
                    logged: true,
                    truncated: false,
                },
                output_path: Some("x.log".into()),
            });
        };
        for position in 1..=24 {
            step(&mut f, position, CheckOutcome::Passed);
        }
        f.app.check_event(checks::Event::Started {
            run: job.run,
            position: 25,
        });
        checks::lock(&job.tail).push(b"SAIDA-DO-ULTIMO\n");
        let buffer = render_at(&f.app, 80, 24, None);
        for text in [
            "Suíte: rodando 25 de 25",
            "Jail: na jail",
            "Rodando agora: cmd25",
            "SAIDA-DO-ULTIMO",
            "24. cmd24 — passou",
            "resultados anteriores",
        ] {
            assert_has(&buffer, text);
        }

        step(&mut f, 25, CheckOutcome::Failed);
        f.app.check_event(checks::Event::Done {
            run: job.run,
            outcome: RunOutcome::Failed,
            duration: Duration::from_secs(25),
            after: checks::After::Same,
            error: None,
        });
        let area = Rect::new(0, 0, 80, 24);
        let mut seen = String::new();
        let mut key = |f: &mut Fixture, code: KeyCode| {
            // The window the loop gives before each key.
            let (rows, max) = prompt_window(&f.app, area).expect("a panel that scrolls");
            f.app.set_prompt_window(rows, max);
            f.app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
            let buffer = render_at(&f.app, 80, 24, None);
            assert_has(&buffer, "Suíte: falhou");
            assert_has(&buffer, "b devolver ao Dev");
            assert_has(&buffer, "PgUp/PgDn rolar · linhas ");
            seen.push_str(&text(&buffer));
        };
        key(&mut f, KeyCode::PageUp);
        for _ in 0..5 {
            key(&mut f, KeyCode::PageDown);
        }
        for i in 1..=25 {
            assert!(seen.contains(&format!("{i}. cmd{i:02} — ")), "{i}: {seen}");
        }
        let log = format!("{}-25.log", job.run);
        assert_has(&render_at(&f.app, 80, 24, None), &log);
        // Back at the start on another node, and no scroll where everything fits.
        f.app.select(tnode(&f.app, "NS-1"));
        f.app.select(NodeId::ReviewChecks(job.run));
        assert_has(&render_at(&f.app, 80, 24, None), "1. cmd01 — passou");
        assert!(!text(&render_at(&f.app, 140, 60, None)).contains("PgUp/PgDn"));
        for (width, height) in [(20, 6), (40, 12), (1, 1)] {
            render_at(&f.app, width, height, None);
        }
    }

    /// The rows of the panel (the right half of the screen), with no blanks nor borders, joined: a
    /// path cut in rows is found whole.
    fn panel_text(buffer: &Buffer) -> String {
        let area = buffer.area;
        let mut text = String::new();
        for y in 0..area.height {
            for x in area.width / 2..area.width {
                text.push_str(buffer[(x, y)].symbol());
            }
        }
        text.retain(|c| !c.is_whitespace() && !('\u{2500}'..='\u{257f}').contains(&c));
        text
    }

    /// A title, an agent and an error of any size never take the panel: in 40×24 the state, the
    /// jail, the command and the output stay while it runs, and the log is reached at its end.
    #[test]
    fn a_long_head_never_hides_the_suite() {
        let area = Rect::new(0, 0, 40, 24);
        for (jail, round) in [(true, false), (false, false), (true, true)] {
            let (mut f, root) = if round {
                with_running(&["proj"])
            } else {
                with_tree()
            };
            let db = Db::open(&root.join("nick.db")).unwrap();
            let long = "0".repeat(400);
            db.connection()
                .execute("UPDATE tickets SET title = ?1", [&long])
                .unwrap();
            f.app = f.app.with_suite_reader(Box::new(move |_| {
                Ok(checks::Suite {
                    checks: checks::parse(b"cargo test")?,
                    timeout: Duration::from_secs(1800),
                    invalid_timeout: false,
                    jail: jail_policy(jail),
                    venv: None,
                })
            }));
            f.app.focus = Focus::List;
            if round {
                let id = f.app.agents[0].id;
                db.connection()
                    .execute("UPDATE agents SET stage = 'review', name = ?1", [&long])
                    .unwrap();
                f.app.refresh_tree();
                f.app.select(NodeId::Agent(id));
            } else {
                f.app.refresh_tree();
                f.app.select(tnode(&f.app, "NS-1"));
            }
            press(&mut f, 's');
            let job = f.app.take_check_job().expect("a suite");
            checks::lock(&job.tail).push(b"SAIDA\n");
            let shown = panel_text(&render_at(&f.app, 40, 24, None));
            let place = if jail {
                "Jail:najail"
            } else {
                "Jail:FORADAJAIL"
            };
            for part in [
                "Suíte:rodando1de1",
                place,
                "Rodandoagora:cargotest",
                "SAIDA",
            ] {
                assert!(shown.contains(part), "{jail} {round} {part}: {shown}");
            }

            // One row each for the title and the agent, and both are there.
            assert!(shown.matches('0').count() < 36, "{shown}");
            assert_eq!(shown.contains("Agente:"), round, "{shown}");

            f.app.check_event(checks::Event::Step {
                run: job.run,
                result: CheckResult {
                    position: 1,
                    command: "cargo test".into(),
                    outcome: CheckOutcome::Failed,
                    exit_code: Some(101),
                    duration: Some(Duration::from_secs(1)),
                    logged: true,
                    truncated: false,
                },
                output_path: Some("x.log".into()),
            });
            f.app.check_event(checks::Event::Done {
                run: job.run,
                outcome: RunOutcome::Error,
                duration: Duration::from_secs(1),
                after: checks::After::Same,
                error: Some(format!("{}FIM", "erro ".repeat(80))),
            });
            let mut seen = String::new();
            for _ in 0..40 {
                let (rows, max) = prompt_window(&f.app, area).expect("a panel that scrolls");
                f.app.set_prompt_window(rows, max);
                let shown = panel_text(&render_at(&f.app, 40, 24, None));
                assert!(shown.contains("Suíte:comerro"), "{shown}");
                assert!(shown.contains("xdescartar"), "{shown}");
                // Before the first PgDn too: nothing else on the screen says how to scroll.
                assert!(shown.contains("PgUp/PgDn"), "{shown}");
                seen.push_str(&shown);
                f.app
                    .handle_key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE));
            }
            assert!(seen.contains("FIM"), "the error is read whole: {seen}");
            let shown = panel_text(&render_at(&f.app, 40, 24, None));
            assert!(shown.contains(&format!("{}-1.log", job.run)), "{shown}");
        }
    }

    // ---- the way back to the Development (NS-108) ----

    use crate::app::{GiveBack, Recipient, RecipientState, StaleChoice};
    use crate::giveback::{Pending, Round};

    /// The text of the dialog with the title "Devolver ao Dev", and the help of the screen, without
    /// spaces nor borders.
    fn give_back_text(buffer: &Buffer) -> String {
        let (top, at) = find(buffer, "Devolver ao Dev").expect("the dialog");
        // Two columns after the corner: `┌ Devolver`.
        let left = at - 2;
        let width = buffer.area.width;
        let right = (left + 1..width)
            .find(|&x| ["┐", "┓", "╮", "╗"].contains(&buffer[(x, top)].symbol()))
            .expect("its corner");
        let mut text = String::new();
        for y in top..buffer.area.height {
            for x in left..=right {
                text.push_str(buffer[(x, y)].symbol());
            }
        }
        text.retain(|c| !c.is_whitespace() && !('\u{2500}'..='\u{257f}').contains(&c));
        text
    }

    fn give_back(live: Option<bool>, context: Option<i64>) -> GiveBack {
        let review = |stale_review| Pending {
            run: Some(7),
            review: Some(Round {
                number: 2,
                at: "2026-12-29T10:00:00Z".into(),
                severity: [1, 2, 0],
            }),
            stale_review,
            unreadable: false,
        };
        GiveBack {
            ticket: 1,
            key: "NS-1".into(),
            last_receiver: None,
            agents: live
                .map(|live| Recipient {
                    id: 1,
                    name: "proj · Dev · NS-1".into(),
                    engine: crate::agents::Engine::Claude,
                    opened_at: "2026-12-29T10:15:00Z".into(),
                    state: if live {
                        RecipientState::Live
                    } else {
                        RecipientState::Stopped
                    },
                    context,
                    pending: Ok(review(false)),
                })
                .into_iter()
                .collect(),
            fresh: review(false),
            suite: Some("falhou, 1 de 3".into()),
            limit: 100_000,
            invalid_limit: false,
        }
    }

    /// The dialog says what goes, to whom and the size of its context, in 40 and 80 columns, with
    /// every option on the screen.
    #[test]
    fn the_dialog_of_the_way_back() {
        let shown = |view: &GiveBack, index: usize, width: u16| {
            let (mut f, _) = with_tree();
            f.app.dialog = Some(Dialog::GiveBack {
                view: Box::new(view.clone()),
                index,
            });
            let buffer = render_at(&f.app, width, 24, None);
            give_back_text(&buffer)
        };
        let new = "AbrirumDesenvolvimentonovocomamensagem";
        for width in [40, 80] {
            let live = give_back(Some(true), Some(40_000));
            let text = shown(&live, 0, width);
            for part in [
                "DevolveraoDev",
                "Suíte:falhou,1de3",
                "Review:rodada2,alta1,média2,baixa0",
                "Claude·abertoem2026-12-2910:15UTC·rodando",
                "Contexto:40.000tokens(limite100.000)",
                ">Colarnoterminaldeproj·Dev·NS-1",
                new,
            ] {
                assert!(text.contains(part), "{width} {part}: {text}");
            }
            assert!(!text.contains("mesmocódigo"));

            let big = give_back(Some(true), Some(298_000));
            let text = shown(&big, 1, width);
            for part in [
                "Contexto:298.000tokens·GRANDE(limite100.000)",
                "HáoutroDesenvolvimentorodando:elesficamnomesmocódigo.",
                &format!(">{new}"),
            ] {
                assert!(text.contains(part), "{width} {part}: {text}");
            }

            let mut off = give_back(Some(true), Some(298_000));
            off.limit = 0;
            let text = shown(&off, 0, width);
            assert!(text.contains("Contexto:298.000tokens"), "{width}: {text}");
            assert!(
                !text.contains("GRANDE") && !text.contains("limite"),
                "{text}"
            );

            let mut stopped = give_back(Some(false), None);
            stopped.invalid_limit = true;
            let text = shown(&stopped, 0, width);
            for part in [
                "UTC·parado",
                "Contexto:semdados",
                "CONTEXT_LIMITinválido:valeopadrão.",
                ">Retomarproj·Dev·NS-1comamensagem",
            ] {
                assert!(text.contains(part), "{width} {part}: {text}");
            }

            let mut none = give_back(None, None);
            none.fresh.review = None;
            none.fresh.unreadable = true;
            let text = shown(&none, 0, width);
            for part in [
                "ONS-1nãotemagentedeDesenvolvimento.",
                "OrelatóriodoReviewnãopôdeserlido:elenãovai.",
                &format!(">{new}"),
            ] {
                assert!(text.contains(part), "{width} {part}: {text}");
            }
            assert!(!text.contains("Contexto:"));
        }
    }

    #[test]
    fn give_back_indents_results_and_separates_sections_when_space_allows() {
        let (mut f, _) = with_tree();
        f.app.dialog = Some(Dialog::GiveBack {
            view: Box::new(give_back(Some(true), Some(40_000))),
            index: 1,
        });
        let buffer = render_at(&f.app, 80, 24, None);
        let (_, left) = find(&buffer, "O NS-1 volta").unwrap();
        let (review, column) = find(&buffer, "Review: rodada").unwrap();
        assert_eq!(column, left + 2);
        assert_eq!(find(&buffer, "Suíte: falhou"), Some((review - 1, left + 2)));
        let (first, _) = find(&buffer, "Colar no terminal").unwrap();
        let (last, _) = find(&buffer, "> Abrir um Desenvolvimento").unwrap();
        let (warning, _) = find(&buffer, "Há outro Desenvolvimento").unwrap();
        assert_eq!(first, review + 2);
        assert_eq!(warning, last + 2);
        for row in [first - 1, warning - 1] {
            assert!((left..buffer.area.width - left).all(|x| buffer[(x, row)].symbol() == " "));
        }
    }

    #[test]
    fn give_back_window_keeps_every_selected_option_whole() {
        let (mut f, _) = with_tree();
        let mut view = give_back(Some(true), Some(100000));
        let first = view.agents[0].clone();
        view.agents = (0..6)
            .map(|id| Recipient {
                id,
                name: format!("Dev-{id}"),
                context: Some(100000 + id),
                ..first.clone()
            })
            .collect();
        for width in [40, 80] {
            for index in 0..=6 {
                f.app.dialog = Some(Dialog::GiveBack {
                    view: Box::new(view.clone()),
                    index,
                });
                let text = give_back_text(&render_at(&f.app, width, 24, None));
                if index == 6 {
                    assert!(
                        text.contains(">AbrirumDesenvolvimentonovocomamensagem"),
                        "{text}"
                    );
                } else {
                    let big = if index == 0 { "" } else { "·GRANDE" };
                    let option = format!(
                        ">ColarnoterminaldeDev-{index}Claude·abertoem2026-12-2910:15UTC·rodando\
                         Contexto:100.00{index}tokens{big}(limite100.000)"
                    );
                    assert!(text.contains(&option), "{text}");
                }
                assert!(text.contains("mesmocódigo"), "{text}");
                let start = (0..6)
                    .find(|i| text.contains(&format!("Dev-{i}")))
                    .unwrap_or(6);
                let end = if text.contains("AbrirumDesenvolvimento") {
                    7
                } else {
                    (0..6)
                        .rfind(|i| text.contains(&format!("Dev-{i}")))
                        .unwrap()
                        + 1
                };
                assert_eq!(text.contains("↑mais"), start > 0, "{text}");
                assert_eq!(text.contains("↓mais"), end < 7, "{text}");
                if start > 0 {
                    assert!(text.contains(&format!("↑mais{start}")));
                }
                if end < 7 {
                    assert!(text.contains(&format!("↓mais{}", 7 - end)));
                }
            }
        }
        render_at(&f.app, 5, 3, None);
    }

    #[test]
    fn give_back_explains_disabled_choices() {
        use crate::giveback::Refusal;
        let (mut f, _) = with_tree();
        for (state, reason, detail, header) in [
            (
                RecipientState::Stopped,
                Refusal::AlreadyDelivered,
                "járecebeu",
                "Esteagentejárecebeuoúltimoresultado.",
            ),
            (
                RecipientState::Stopped,
                Refusal::Unreadable,
                "nãolido",
                "OrelatóriodoReviewnãopôdeserlido.",
            ),
            (
                RecipientState::Elsewhere("busy".into()),
                Refusal::AlreadyDelivered,
                "emoutronick",
                "Esteagenteestáabertoemoutronick.",
            ),
        ] {
            let mut view = give_back(Some(true), None);
            view.agents.push(view.agents[0].clone());
            view.agents[0].state = state;
            view.agents[0].pending = Err(reason);
            f.app.dialog = Some(Dialog::GiveBack {
                view: Box::new(view),
                index: 0,
            });
            for width in [40, 80] {
                let text = give_back_text(&render_at(&f.app, width, 24, None));
                assert!(
                    text.contains(header)
                        && text.contains(">proj·Dev·NS-1Claude")
                        && text.split(">proj").nth(1).unwrap().contains(detail),
                    "{text}"
                );
            }
        }
    }

    /// What is listed is what the selected option gives: a new agent gets the suite the old one
    /// already has.
    #[test]
    fn the_dialog_lists_what_the_option_gives() {
        let mut view = give_back(Some(true), None);
        view.agents[0].pending.as_mut().unwrap().run = None;
        view.fresh.stale_review = true;
        let text = |index: usize| {
            giveback::dialog_lines(&view, index, 76, 22)
                .iter()
                .map(|line| line.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert!(!text(0).contains("Suíte:") && text(1).contains("Suíte: falhou"));
        assert!(!text(0).contains("mais novo") && text(1).contains("mais novo"));
    }

    #[test]
    fn the_question_of_a_stale_round() {
        // Before the dialog, and after the choice of a new agent, the only one to get the round.
        let mut only_new = give_back(Some(true), None);
        only_new.agents[0].pending.as_mut().unwrap().review = None;
        for (view, choice) in [
            (give_back(None, None), StaleChoice::BeforeDialog(0)),
            (only_new, StaleChoice::BeforeDelivery(1)),
        ] {
            let (mut f, _) = with_tree();
            f.app.dialog = Some(Dialog::ConfirmStaleGiveBack {
                view: Box::new(view),
                choice,
            });
            let buffer = render_at(&f.app, 40, 24, None);
            let text = give_back_text(&buffer);
            assert!(text.contains("maisnovoquearodada2gravada"), "{text}");
            assert!(text.contains("Devolverassimmesmo?(s/N)"), "{text}");
            assert_has(&buffer, "s devolver");
        }
    }

    /// The last results by the room: none, the count, the count with the newest, and, when they
    /// fit exactly, all of them with no count.
    #[test]
    fn the_last_results_fill_the_room_exactly() {
        let (mut f, job) = with_running_suite(true);
        end_suite(&mut f, job.run, RunOutcome::Failed);
        let mut node = f.app.check_node(job.run).expect("the run").clone();
        for (i, result) in node.results.iter_mut().enumerate() {
            result.outcome = CheckOutcome::Passed;
            result.command = format!("cmd{i}");
        }
        node.results.push(node.results[1].clone());
        let last = |room: usize| -> Vec<String> {
            suite::last_results(&f.app, &node, 60, room)
                .iter()
                .map(|line| line.to_string())
                .collect()
        };
        assert!(last(0).is_empty());
        assert_eq!(last(1), ["… 3 resultados anteriores"]);
        let two = last(2);
        assert_eq!(two[0], "… 2 resultados anteriores");
        assert!(two.len() == 2 && two[1].contains("cmd1"), "{two:?}");
        let all = last(3);
        assert!(all.len() == 3 && all[0].contains("cmd0"), "{all:?}");
        assert_eq!(last(9), all);
    }

    /// The keys the panel cites are the ones of the table on the place.
    #[test]
    fn the_keys_of_the_suite_panel_are_the_ones_of_the_table() {
        for (outcome, place) in [
            (RunOutcome::Running, Place::ReviewChecksInterrupted),
            (RunOutcome::Failed, Place::ReviewChecksWaiting),
            (RunOutcome::TimedOut, Place::ReviewChecksWaiting),
            (RunOutcome::Error, Place::ReviewChecksWaiting),
            (RunOutcome::Passed, Place::ReviewChecksWaiting),
        ] {
            let passed = outcome == RunOutcome::Passed;
            let hint = suite::check_hint(outcome, false);
            assert_eq!(hint.contains("a o agente roda"), !passed, "{hint}");
            let help = help_text_for(
                &fixture().app,
                (place, false, false, false),
                false,
                None,
                None,
                Marks {
                    passed,
                    ..Marks::default()
                },
            );
            assert_eq!(help.contains("a o agente roda"), !passed, "{help}");
            for item in hint.split(" · ") {
                assert!(help.contains(item), "{place:?} {item}: {help}");
            }
        }
    }

    /// The `a` on the node of a suite: on the panel and on the help, but not when it passed; and
    /// the question of resuming a stopped agent for it.
    #[test]
    fn the_a_is_shown_only_on_a_suite_that_did_not_pass() {
        for (outcome, shown) in [(RunOutcome::Failed, true), (RunOutcome::Passed, false)] {
            let (mut f, job) = with_running_suite(true);
            end_suite(&mut f, job.run, outcome);
            f.app.select(NodeId::ReviewChecks(job.run));
            assert_eq!(help_text(&f.app).contains("a o agente roda"), shown);
            let panel = panel_text(&render_at(&f.app, 140, 40, None));
            assert_eq!(panel.contains("aoagenteroda"), shown, "{panel}");
        }
        let (mut f, _) = with_tree();
        for (handover, ask) in [
            (Handover::Result, "Retomar com o resultado da suíte? (s/N)"),
            (
                Handover::Request,
                "Retomar pedindo que ele rode a suíte? (s/N)",
            ),
        ] {
            f.app.dialog = Some(Dialog::ConfirmResumeChecks {
                run: 1,
                agent: 1,
                handover,
                name: "proj".into(),
            });
            assert_has(&render_at(&f.app, 140, 30, None), ask);
        }
    }

    /// The question before the Review: every command, and where they run.
    #[test]
    fn the_question_of_the_suite_shows_the_commands_and_the_jail() {
        let (mut f, _) = with_tree();
        for (jail, place) in [(true, "na jail"), (false, "FORA DA JAIL")] {
            f.app.dialog = Some(Dialog::AskChecks {
                form: Box::new(Dialog::ConfirmQuit),
                suite: checks::Suite {
                    checks: checks::parse(b"cargo test; npm run lint").unwrap(),
                    timeout: Duration::from_secs(60),
                    invalid_timeout: false,
                    jail: jail_policy(jail),
                    venv: None,
                },
                index: 0,
            });
            let buffer = render_at(&f.app, 140, 30, None);
            assert_has(
                &buffer,
                &format!("Rodar a suíte antes da IA? 2 comandos, {place}:"),
            );
            assert_has(&buffer, "npm run lint");
            assert!(!text(&buffer).contains("venv"), "no venv, no word of it");
            if let Some(Dialog::AskChecks { suite, .. }) = &mut f.app.dialog {
                suite.venv = Some(checks::Venv::Hidden);
            }
            assert_has(
                &render_at(&f.app, 140, 30, None),
                "Com a venv do projeto: .venv/",
            );
            assert_has(&buffer, "> Rodar a suíte (recomendado)");
            assert_has(&buffer, "  Abrir sem a suíte (o agente roda)");
        }
    }

    /// The round of an agent that is in the jail, or stopped: a suite out of the jail says so by
    /// itself, on the node, on the border of the terminal and on the panel.
    #[test]
    fn a_round_out_of_the_jail_is_marked_apart_from_the_agent() {
        let (mut f, root) = with_running(&["proj"]);
        let db = Db::open(&root.join("nick.db")).unwrap();
        let id = f.app.agents[0].id;
        db.connection()
            .execute("UPDATE agents SET stage = 'review' WHERE id = ?1", [id])
            .unwrap();
        f.app = f.app.with_suite_reader(Box::new(|_| {
            Ok(checks::Suite {
                checks: checks::parse(b"cargo test")?,
                timeout: Duration::from_secs(60),
                invalid_timeout: false,
                jail: jail_policy(false),
                venv: None,
            })
        }));
        f.app.agents[0].jail = true;
        f.app.focus = Focus::List;
        f.app.refresh_tree();
        press(&mut f, 's');
        let label = |f: &Fixture| {
            let row = *f
                .app
                .visible()
                .iter()
                .find(|row| row.id == NodeId::Agent(id))
                .unwrap();
            marquee_text(&f.app, &row)
        };
        assert!(label(&f).contains("suíte [FORA DA JAIL]"), "{}", label(&f));
        let buffer = render(&f.app);
        assert_has(&buffer, "Jail: FORA DA JAIL");
        f.app.focus = Focus::Terminal;
        let buffer = render(&f.app);
        assert_has(&buffer, "suíte rodando 1 de 1");
        assert_has(&buffer, "FORA DA JAIL ━");
        f.app.focus = Focus::List;
        f.app.agent_ended(id, 0);
        f.app.select(NodeId::Agent(id));
        f.app.refresh_tree();
        assert!(label(&f).contains("suíte [FORA DA JAIL]"), "{}", label(&f));
        let buffer = render_at(&f.app, 140, 30, None);
        assert_has(&buffer, "Suíte: rodando");
        assert_has(&buffer, "Jail: FORA DA JAIL");

        // The keys its panel cites are the ones of the place: running, waiting, interrupted.
        let cited = |f: &Fixture, place: Place| {
            assert_eq!(f.app.place(), place);
            let hint = suite::check_hint(f.app.agent_checks(id).unwrap().run.outcome, true);
            assert_has(&render_at(&f.app, 140, 30, None), hint);
            for item in hint.split(" · ") {
                assert!(help_text(&f.app).contains(item), "{place:?} {item}");
            }
        };
        assert_eq!(f.app.place(), Place::StoppedAgentChecksRunning);
        let run = f.app.agent_checks(id).unwrap().run.id;
        end_suite(&mut f, run, RunOutcome::Failed);
        cited(&f, Place::StoppedAgentChecksWaiting);
        db.connection()
            .execute("UPDATE check_runs SET outcome = 'running'", [])
            .unwrap();
        f.app.refresh_tree();
        cited(&f, Place::StoppedAgentChecksInterrupted);
        assert!(label(&f).contains(" · suíte interrompida"), "{}", label(&f));
    }

    /// `s` on a Review shows the output of its suite on the panel, only to read, with the agent
    /// live or stopped; the terminal of a live one is a key away, and the agent goes on whatever
    /// the end of the suite.
    #[test]
    fn a_round_shows_its_output_on_the_panel_of_the_agent() {
        let (mut f, root) = with_running(&["proj"]);
        let db = Db::open(&root.join("nick.db")).unwrap();
        let id = f.app.agents[0].id;
        db.connection()
            .execute("UPDATE agents SET stage = 'review' WHERE id = ?1", [id])
            .unwrap();
        f.app = f.app.with_suite_reader(Box::new(|_| {
            Ok(checks::Suite {
                checks: checks::parse(b"cargo test")?,
                timeout: Duration::from_secs(60),
                invalid_timeout: false,
                jail: jail_policy(true),
                venv: None,
            })
        }));
        let mut parser = vt100::Parser::new(24, 80, 0);
        parser.process(b"TELA-DO-AGENTE");
        let draw = |f: &Fixture| render_at(&f.app, 140, 30, Some(parser.screen()));
        f.app.focus = Focus::List;
        f.app.refresh_tree();
        for live in [true, false] {
            if !live {
                f.app.agent_ended(id, 0);
            }
            f.app.select(NodeId::Agent(id));
            f.app.refresh_tree();
            press(&mut f, 's');
            let job = f.app.take_check_job().expect("a suite");
            checks::lock(&job.tail).push(b"SAIDA-DA-SUITE\n");
            let buffer = draw(&f);
            assert_has(&buffer, "SAIDA-DA-SUITE");
            assert_has(&buffer, "Rodando agora: cargo test");
            assert!(find(&buffer, "TELA-DO-AGENTE").is_none());
            // A key goes to the tree, never to the program.
            let key = KeyEvent::new(KeyCode::Char('z'), KeyModifiers::NONE);
            assert_eq!(f.app.handle_key(key), crate::app::Action::None);
            assert_eq!(f.app.agent(id).is_some(), live);
            if live {
                assert_eq!(f.app.shown(), None, "its output is not seen");
                assert!(f.app.hidden_output(id, "novo"));
                f.app
                    .handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
                assert!(f.app.on_terminal() && !f.app.agent(id).unwrap().unseen);
                assert_has(&draw(&f), "TELA-DO-AGENTE");
                f.app.focus = Focus::List;
                assert_has(&draw(&f), "SAIDA-DA-SUITE");
            }
            // The end waits on the same panel; dropped, the agent is back.
            end_suite(&mut f, job.run, RunOutcome::Failed);
            assert_has(&draw(&f), "g seguir para o Review");
            press(&mut f, 'x');
            press(&mut f, 's');
            assert_eq!(f.app.agent(id).is_some(), live);
            if live {
                assert_has(&draw(&f), "TELA-DO-AGENTE");
                assert_eq!(f.app.shown(), Some(id));
            } else {
                assert_has(&draw(&f), "r retomar esta conversa");
            }
        }
    }

    /// A round on a live agent is on its node and on the bottom border: its terminal keeps the
    /// size.
    #[test]
    fn a_round_never_resizes_the_terminal_of_the_agent() {
        let (mut f, root) = with_running(&["proj"]);
        let db = Db::open(&root.join("nick.db")).unwrap();
        let id = f.app.agents[0].id;
        db.connection()
            .execute("UPDATE agents SET stage = 'review' WHERE id = ?1", [id])
            .unwrap();
        f.app = f.app.with_suite_reader(Box::new(|_| {
            Ok(checks::Suite {
                checks: checks::parse(b"cargo test")?,
                timeout: Duration::from_secs(60),
                invalid_timeout: false,
                jail: jail_policy(true),
                venv: None,
            })
        }));
        f.app.focus = Focus::List;
        f.app.refresh_tree();
        assert!(help_text(&f.app).contains("s nova rodada"));
        // The bar with the message of the start may take a row of its own.
        f.app.status = Some("x".into());
        let area = Rect::new(0, 0, 100, 30);
        let size = |f: &Fixture| agent_area(&f.app, area, f.app.agent(id).unwrap());
        let before = size(&f);
        press(&mut f, 's');
        f.app.status = Some("x".into());
        assert_eq!(size(&f), before);
        f.app.focus = Focus::Terminal;
        assert_eq!(size(&f), before);
        let buffer = render(&f.app);
        f.app.focus = Focus::List;
        assert_has(&buffer, "━ suíte rodando 1 de 1 · ");
        let row = *f
            .app
            .visible()
            .iter()
            .find(|row| row.id == NodeId::Agent(id))
            .unwrap();
        assert!(marquee_text(&f.app, &row).contains(" · suíte rodando 1 de 1  "));
        assert!(!help_text(&f.app).contains("x encerrar"));
    }

    /// The text of a section of the variants, whole, as before the NS-96; the one of the suite has
    /// its own words, and no draw nor refusal.
    #[test]
    fn the_sections_of_the_variants_and_of_the_suite() {
        use crate::variants::{Comparison, Interval, Section, SuiteSection, Summary, Verdict};
        let summary = Summary {
            n: 5,
            ticket: Some(24.),
            stage: Some(14.5),
            rounds: Some(2.),
            severity: Some([0.3, 0.2, 0.]),
            interventions: Some(1.),
            reopened: None,
            ..Default::default()
        };
        let section = |name: &str| Section {
            baseline: summary.clone(),
            groups: vec![Comparison {
                name: name.into(),
                summary: summary.clone(),
                ticket: Some(Interval {
                    point: 0.77,
                    low: 0.58,
                    high: 1.04,
                }),
                stage: None,
                draws: 7,
                refused: 2,
                decision: (Verdict::More, "Amostra pequena."),
            }],
        };
        let mut report = crate::variants::VariantReport::default();
        report.sections.insert(
            ("development".into(), "claude".into()),
            section("fast · abcdef12"),
        );
        let lines_of = |report: &crate::variants::VariantReport| {
            let mut lines = Vec::new();
            variant_lines(report, &mut lines, 80);
            lines
        };
        let numbers = [
            "ticket 24 · etapa 14,5",
            "rodadas 2 · alta 0,3 · média 0,2 · baixa 0",
            "intervenções 1 · reaberturas sem dados",
        ];
        let ratios = ["ticket 0,77× (90%: 0,58–1,04)", "etapa sem dados"];
        let expected = |head: &[&str], base: &str, group: &str, tail: &[&str]| {
            let mut all: Vec<String> = head.iter().map(|l| l.to_string()).collect();
            all.push(format!("{base} · 5 tickets"));
            all.extend(numbers.map(String::from));
            all.push(format!("{group} · 5 tickets"));
            all.extend(numbers.map(String::from));
            all.extend(ratios.map(String::from));
            all.extend(tail.iter().map(|l| l.to_string()));
            all
        };
        assert_eq!(
            lines_of(&report),
            expected(
                &["Variantes · Desenvolvimento · Claude"],
                "padrão",
                "fast · abcdef12",
                &[
                    "amostra pequena: 5 de 8 no padrão, 5 de 8 na variante",
                    "recusas: 2 de 7 sorteios",
                    "muitas recusas: o resultado pode estar enviesado",
                    "Veredito sugerido: testar mais. Amostra pequena.",
                ],
            )
        );
        report.sections.clear();
        report.suite.insert(
            "codex".into(),
            SuiteSection {
                section: section("com resumo"),
                mixed: 3,
            },
        );
        assert_eq!(
            lines_of(&report),
            expected(
                &["Suíte antes do Review · Codex"],
                "sem resumo",
                "com resumo",
                &[
                    "amostra pequena: 5 de 8 sem resumo, 5 de 8 com resumo",
                    "Veredito sugerido: testar mais. Amostra pequena.",
                    "mistos: 3 (fora da comparação)",
                ],
            )
        );

        // NS-109: the small sample says the group it is of.
        report.suite.insert(
            "codex".into(),
            SuiteSection {
                section: section("suíte pelo agente"),
                mixed: 0,
            },
        );
        assert_eq!(
            lines_of(&report),
            expected(
                &["Suíte antes do Review · Codex"],
                "sem resumo",
                "suíte pelo agente",
                &[
                    "amostra pequena: 5 de 8 sem resumo, 5 de 8 suíte pelo agente",
                    "Veredito sugerido: testar mais. Amostra pequena.",
                ],
            )
        );

        // NS-108: what is measured is the consumption of the corrections, not of the stage.
        report.suite.clear();
        report.givebacks.insert(
            "claude".into(),
            SuiteSection {
                section: section("com entrega"),
                mixed: 2,
            },
        );
        let of_corrections: Vec<String> = expected(
            &["Correções devolvidas ao Dev · Claude"],
            "sem entrega",
            "com entrega",
            &[
                "amostra pequena: 5 de 8 sem entrega, 5 de 8 com entrega",
                "Veredito sugerido: testar mais. Amostra pequena.",
                "mistos: 2 (fora da comparação)",
            ],
        )
        .iter()
        .map(|line| line.replace("etapa", "correções"))
        .collect();
        assert_eq!(lines_of(&report), of_corrections);
    }
}

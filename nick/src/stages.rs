//! The auto_scrum stages and forms (NS-35), including the epic plan (NS-66). Each type has a
//! menu label, a `Stage` (the database keeps the stage, not the type) and a list of questions.
//! For the types from the old script, the menu follows `choose_type` and the questions keep
//! the order, labels and rules of `ask_questions_<type>`. The script was
//! removed in the NS-75 (.nick/HISTORY.md, NS-75): the labels live only here, and the tests hold them literally
//! (the menu as it was captured before the removal). The form only collects the answers: the prompt
//! is built by `launcher::render` (by prompt.rs; through bin/nick-agent and its bridge from the
//! NS-78 to the NS-81, by bash before), and nothing here reads a template or the project config.

use crate::agents::Stage;
use crate::docs;
use crate::tickets::{INVALID_ID_MESSAGE, jira_id_valid};

/// The stages of the agents of an epic (NS-40): only PO and Tech Leader, the long conversations
/// of a plan that outlives a ticket. The only source of the rule: the menu of an epic
/// (`StageType::epic_menu`), `agents::open` and the test that compares it with the CHECK of the
/// migration 7.
pub const EPIC_STAGES: [Stage; 2] = [Stage::Po, Stage::TechLeader];

/// A type of conversation of the auto_scrum menu (the `$TYPE` of the stages).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StageType {
    Po,
    PoDiscussion,
    PoJira,
    PoSentry,
    PoEpicPlan,
    TechLeader,
    TechLeaderJira,
    Development,
    Review,
}

/// How a field is answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// One line typed in the form, trimmed as `read -r` does (`trim_read`).
    Line,
    /// A long text written in `$EDITOR` (`read_via_editor`), taken as the editor left it, without
    /// the final line breaks (`$(cat ...)`), never trimmed.
    Editor,
}

/// The rule of a field, the same words as `type_answers` of the old bin/nick-agent (NS-67, D4). What
/// counts as empty for `Required` and `Optional` is what `read` leaves of the answer: a line is
/// trimmed (`trim_read`), and an editor text made only of spaces, tabs and line breaks is empty
/// too, though a text that is not is sent as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// `read_required` (`required`): empty is refused.
    Required,
    /// `read_optional` (`optional`): empty is not sent.
    Optional,
    /// At least one field with this rule must be nonblank.
    AnyOf,
    /// `read_via_editor` (`text`): only the real empty is refused; a text of only blanks is
    /// taken. The long descriptions of PO and Tech Leader.
    Text,
    /// `read_jira_id`: required, and `jira_id_valid` must accept it.
    JiraId,
    /// The plan of Dev and Review: optional; its label shows the default with the current ID.
    Plan,
}

/// A question of a form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Field {
    /// The text of the question in the script, without the `: ` (for `Rule::Plan`, the start of
    /// it: see `field_label`).
    pub label: &'static str,
    /// The flag of the answer in the request of `launcher::render` (the argument of the old
    /// `bin/nick-agent --render`, kept as the name of the answer).
    pub flag: &'static str,
    pub rule: Rule,
    pub input: Input,
}

/// The start of the label of the plan, before the default path (`ask_questions_development`).
pub const PLAN_LABEL_START: &str = "Arquivo do plano (opcional, Enter para usar ";

/// Shown on the first `AnyOf` field when the whole group is blank.
pub const ANY_OF_MESSAGE: &str = "Informe o assunto ou o caminho de um plano existente.";

const TITLE_PO: Field = Field {
    label: "Título do pedido",
    flag: "--title",
    rule: Rule::Required,
    input: Input::Line,
};
const DESCRIPTION_PO: Field = Field {
    label: "Descrição do pedido",
    flag: "--description",
    rule: Rule::Text,
    input: Input::Editor,
};
const SUBJECT: Field = Field {
    label: "Assunto para discutir",
    flag: "--title",
    rule: Rule::Required,
    input: Input::Editor,
};
const JIRA_LINK: Field = Field {
    label: "Link do ticket no Jira",
    flag: "--jira-link",
    rule: Rule::Required,
    input: Input::Line,
};
const EXTRA_DESCRIPTION: Field = Field {
    label: "Descrição extra (opcional: editor vazio não envia nada)",
    flag: "--description",
    rule: Rule::Optional,
    input: Input::Editor,
};
const SENTRY_LINK: Field = Field {
    label: "Link do issue no Sentry",
    flag: "--sentry-link",
    rule: Rule::Required,
    input: Input::Line,
};
const JIRA_ID: Field = Field {
    label: "ID do Jira (ex: SC-123)",
    flag: "--jira-id",
    rule: Rule::JiraId,
    input: Input::Line,
};
const TITLE_TASK: Field = Field {
    label: "Título da tarefa",
    flag: "--title",
    rule: Rule::Required,
    input: Input::Line,
};
const DESCRIPTION_CONTEXT: Field = Field {
    label: "Descrição / contexto",
    flag: "--description",
    rule: Rule::Text,
    input: Input::Editor,
};
const EXTRA_CONTEXT: Field = Field {
    label: "Contexto extra (opcional: editor vazio não envia nada)",
    flag: "--description",
    rule: Rule::Optional,
    input: Input::Editor,
};
const PLAN: Field = Field {
    label: PLAN_LABEL_START,
    flag: "--plan-path",
    rule: Rule::Plan,
    input: Input::Line,
};

/// Roles with at least one available type, in `Stage::ALL` order.
pub fn roles(types: &[StageType]) -> Vec<Stage> {
    Stage::ALL
        .into_iter()
        .filter(|&role| types.iter().any(|kind| kind.stage() == role))
        .collect()
}

/// Available types of one role, preserving the menu order.
pub fn types_of_role(types: &[StageType], role: Stage) -> Vec<StageType> {
    types
        .iter()
        .copied()
        .filter(|kind| kind.stage() == role)
        .collect()
}

/// The menu spells out Desenvolvimento. `Stage::label()` keeps Dev for agent names and the tree.
pub fn role_label(stage: Stage) -> &'static str {
    match stage {
        Stage::Development => "Desenvolvimento",
        other => other.label(),
    }
}

impl StageType {
    /// Every type, in the order of the menu with Jira and Sentry on.
    pub const ALL: [StageType; 9] = [
        StageType::Po,
        StageType::PoDiscussion,
        StageType::PoJira,
        StageType::PoSentry,
        StageType::PoEpicPlan,
        StageType::TechLeader,
        StageType::TechLeaderJira,
        StageType::Development,
        StageType::Review,
    ];

    /// The `$TYPE` of the script (the `--render`/`--type` argument of the launcher).
    pub fn key(self) -> &'static str {
        match self {
            StageType::Po => "po",
            StageType::PoDiscussion => "po_discussion",
            StageType::PoJira => "po_jira",
            StageType::PoEpicPlan => "po_epic_plan",
            StageType::PoSentry => "po_sentry",
            StageType::TechLeader => "tech_leader",
            StageType::TechLeaderJira => "tech_leader_jira",
            StageType::Development => "development",
            StageType::Review => "review",
        }
    }

    /// The text of the menu of `choose_type`.
    pub fn label(self) -> &'static str {
        match self {
            StageType::Po => "PO - Criar ticket",
            StageType::PoDiscussion => "PO - Conversar para definir ticket",
            StageType::PoJira => "PO - Criar ticket a partir do Jira",
            StageType::PoEpicPlan => "PO - Criar ou revisar plano do épico",
            StageType::PoSentry => "PO - Criar ticket a partir do Sentry",
            StageType::TechLeader => "Tech Leader - Criar plano",
            StageType::TechLeaderJira => "Tech Leader - Criar plano a partir do Jira",
            StageType::Development => "Desenvolvimento",
            StageType::Review => "Review",
        }
    }

    /// The type under its role, without the prefix separated by ` - ` in `label()`.
    pub fn short_label(self) -> &'static str {
        let label = self.label();
        label.split_once(" - ").map_or(label, |(_, short)| short)
    }

    /// The stage of the database (`agents.stage`) and of the agent name.
    pub fn stage(self) -> Stage {
        match self {
            StageType::Po
            | StageType::PoDiscussion
            | StageType::PoJira
            | StageType::PoSentry
            | StageType::PoEpicPlan => Stage::Po,
            StageType::TechLeader | StageType::TechLeaderJira => Stage::TechLeader,
            StageType::Development => Stage::Development,
            StageType::Review => Stage::Review,
        }
    }

    /// Project flags gate po_jira and tech_leader_jira on Jira and po_sentry on Sentry.
    /// The launcher also uses this check, without knowing who owns the agent.
    pub fn offered(self, jira: bool, sentry: bool) -> bool {
        match self {
            Self::PoJira | Self::TechLeaderJira => jira,
            Self::PoSentry => sentry,
            _ => true,
        }
    }

    /// Types reserved for an epic even when the project offers them.
    fn epic_only(self) -> bool {
        self == Self::PoEpicPlan
    }

    /// The ticket menu excludes epic-only types and keeps the order of the old script.
    pub fn menu(jira: bool, sentry: bool) -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|kind| kind.offered(jira, sentry) && !kind.epic_only())
            .collect()
    }

    /// Epics offer only types in `EPIC_STAGES` (NS-40), including epic-only types.
    pub fn epic_menu(jira: bool, sentry: bool) -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|kind| kind.offered(jira, sentry) && EPIC_STAGES.contains(&kind.stage()))
            .collect()
    }

    /// The questions of `ask_questions_<type>`, in order.
    pub fn fields(self) -> &'static [Field] {
        match self {
            StageType::Po => &[TITLE_PO, DESCRIPTION_PO],
            StageType::PoDiscussion => &[SUBJECT],
            StageType::PoJira => &[JIRA_LINK, EXTRA_DESCRIPTION],
            StageType::PoEpicPlan => &[
                JIRA_ID,
                Field {
                    label: "Assunto (opcional se informar um plano existente)",
                    rule: Rule::AnyOf,
                    ..SUBJECT
                },
                Field {
                    label: "Caminho de um plano existente (opcional se informar o assunto)",
                    flag: "--plan-path",
                    rule: Rule::AnyOf,
                    input: Input::Line,
                },
            ],
            StageType::PoSentry => &[SENTRY_LINK, EXTRA_DESCRIPTION],
            StageType::TechLeader => &[JIRA_ID, TITLE_TASK, DESCRIPTION_CONTEXT],
            StageType::TechLeaderJira => &[JIRA_LINK, EXTRA_CONTEXT],
            StageType::Development | StageType::Review => &[JIRA_ID, PLAN],
        }
    }

    /// The answers a new form starts with: the Jira ID filled with the key of the ticket or of
    /// the epic (editable, even a provisional one: NS-35), the Jira link (po_jira,
    /// tech_leader_jira) with `jira_link` when there is one (NS-53: `tickets::jira_link`,
    /// editable too), every other one empty.
    pub fn initial_values(self, holder_key: &str, jira_link: Option<&str>) -> Vec<String> {
        self.fields()
            .iter()
            .map(|field| match field.rule {
                Rule::JiraId => holder_key.to_string(),
                _ if *field == JIRA_LINK => jira_link.unwrap_or_default().to_string(),
                _ => String::new(),
            })
            .collect()
    }
}

/// `text` trimmed as `read -r` with the default IFS does: spaces, tabs and line breaks at both
/// ends, and nothing else (a no-break space stays, unlike `str::trim`).
pub fn trim_read(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n'])
}

/// The label of `field` on the screen and in its messages: the label of the script, and for the
/// plan the default path with the ID typed now (`.nick/docs/<ID>/plan.md`; only shown: the path
/// sent to the prompt is computed by the launcher).
pub fn field_label(field: &Field, jira_id: &str) -> String {
    match field.rule {
        Rule::Plan => format!("{PLAN_LABEL_START}{})", docs::plan_path(trim_read(jira_id))),
        _ => field.label.to_string(),
    }
}

/// The message of a required field left empty.
pub fn required_message(label: &str) -> String {
    format!("Esse campo é obrigatório: {label}.")
}

/// A refused answer: the index of its field and the message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub field: usize,
    pub message: String,
}

/// The answers of the request of `launcher::render` for the answers `values` of `kind` (one per
/// field, in order), with the rules of `type_answers` (the old bin/nick-agent, NS-67): a line
/// trimmed as `read` does, an editor text as it is; an empty required one (or Jira ID) refused,
/// an empty optional one left out. Empty means only whitespace as defined by `read` (spaces, tabs
/// and line breaks), except for `Rule::Text`, which rejects only the empty string. Empty `AnyOf`
/// fields are omitted unless all are empty, in which case the first one is refused. An invalid
/// Jira ID gives `INVALID_ID_MESSAGE`. The first refusal in field order wins.
pub fn render_args(
    kind: StageType,
    values: &[String],
) -> Result<Vec<(&'static str, String)>, Refusal> {
    let fields = kind.fields();
    let jira_id = fields
        .iter()
        .position(|field| field.rule == Rule::JiraId)
        .and_then(|i| values.get(i))
        .map_or("", String::as_str);
    let mut args = Vec::new();
    for (index, field) in fields.iter().enumerate() {
        let raw = values.get(index).map_or("", String::as_str);
        let value = match field.input {
            Input::Line => trim_read(raw),
            Input::Editor => raw,
        };
        let refuse = |message: String| Refusal {
            field: index,
            message,
        };
        let empty = match field.rule {
            Rule::Text => value.is_empty(),
            Rule::Required | Rule::AnyOf | Rule::Optional | Rule::JiraId | Rule::Plan => {
                trim_read(value).is_empty()
            }
        };
        if empty {
            match field.rule {
                Rule::AnyOf
                    if !fields
                        .iter()
                        .zip(values)
                        .any(|(f, v)| f.rule == Rule::AnyOf && !trim_read(v).is_empty()) =>
                {
                    return Err(refuse(ANY_OF_MESSAGE.into()));
                }
                Rule::AnyOf | Rule::Optional | Rule::Plan => continue,
                Rule::Required | Rule::Text | Rule::JiraId => {
                    return Err(refuse(required_message(&field_label(field, jira_id))));
                }
            }
        }
        if field.rule == Rule::JiraId && !jira_id_valid(value) {
            return Err(refuse(INVALID_ID_MESSAGE.to_string()));
        }
        args.push((field.flag, value.to_string()));
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_and_types_follow_availability() {
        use StageType::*;
        for jira in [false, true] {
            for sentry in [false, true] {
                let menu = StageType::menu(jira, sentry);
                assert_eq!(roles(&menu), Stage::ALL);
                assert_eq!(
                    roles(&StageType::epic_menu(jira, sentry)),
                    [Stage::Po, Stage::TechLeader]
                );
                for kind in [Development, Review] {
                    assert_eq!(types_of_role(&menu, kind.stage()), [kind]);
                }
                assert_eq!(
                    types_of_role(&menu, Stage::TechLeader),
                    if jira {
                        vec![TechLeader, TechLeaderJira]
                    } else {
                        vec![TechLeader]
                    }
                );
            }
        }
        assert_eq!(roles(&[Development]), [Stage::Development]);
        assert!(roles(&[]).is_empty());
        assert_eq!(
            types_of_role(&StageType::menu(true, true), Stage::Po),
            [Po, PoDiscussion, PoJira, PoSentry]
        );
        assert_eq!(
            types_of_role(&StageType::epic_menu(true, true), Stage::Po),
            [Po, PoDiscussion, PoJira, PoSentry, PoEpicPlan]
        );
    }

    #[test]
    fn role_and_type_labels() {
        assert_eq!(
            Stage::ALL.map(role_label),
            ["PO", "Tech Leader", "Desenvolvimento", "Review"]
        );
        let labels = StageType::ALL.map(StageType::short_label);
        assert_eq!(
            labels,
            [
                "Criar ticket",
                "Conversar para definir ticket",
                "Criar ticket a partir do Jira",
                "Criar ticket a partir do Sentry",
                "Criar ou revisar plano do épico",
                "Criar plano",
                "Criar plano a partir do Jira",
                "Desenvolvimento",
                "Review"
            ]
        );
        for label in labels {
            assert!(!label.starts_with("PO - ") && !label.starts_with("Tech Leader - "));
        }
    }

    #[test]
    fn the_menu_follows_the_flags_in_the_order_of_choose_type() {
        use StageType::*;
        assert_eq!(
            StageType::menu(false, false),
            [Po, PoDiscussion, TechLeader, Development, Review]
        );
        assert_eq!(
            StageType::menu(true, false),
            [
                Po,
                PoDiscussion,
                PoJira,
                TechLeader,
                TechLeaderJira,
                Development,
                Review
            ]
        );
        assert_eq!(
            StageType::menu(false, true),
            [Po, PoDiscussion, PoSentry, TechLeader, Development, Review]
        );
        assert_eq!(
            StageType::menu(true, true),
            StageType::ALL
                .into_iter()
                .filter(|k| *k != PoEpicPlan)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn key_label_and_stage_of_each_type() {
        let expected = [
            ("po", "PO - Criar ticket", Stage::Po),
            (
                "po_discussion",
                "PO - Conversar para definir ticket",
                Stage::Po,
            ),
            ("po_jira", "PO - Criar ticket a partir do Jira", Stage::Po),
            (
                "po_sentry",
                "PO - Criar ticket a partir do Sentry",
                Stage::Po,
            ),
            (
                "po_epic_plan",
                "PO - Criar ou revisar plano do épico",
                Stage::Po,
            ),
            (
                "tech_leader",
                "Tech Leader - Criar plano",
                Stage::TechLeader,
            ),
            (
                "tech_leader_jira",
                "Tech Leader - Criar plano a partir do Jira",
                Stage::TechLeader,
            ),
            ("development", "Desenvolvimento", Stage::Development),
            ("review", "Review", Stage::Review),
        ];
        for (kind, (key, label, stage)) in StageType::ALL.into_iter().zip(expected) {
            assert_eq!(
                (kind.key(), kind.label(), kind.stage()),
                (key, label, stage)
            );
        }
    }

    #[test]
    fn the_fields_of_each_type() {
        let summary = |kind: StageType| -> Vec<(&str, &str, Rule, Input)> {
            kind.fields()
                .iter()
                .map(|f| (f.label, f.flag, f.rule, f.input))
                .collect()
        };
        use Input::*;
        use Rule::*;
        assert_eq!(
            summary(StageType::Po),
            [
                ("Título do pedido", "--title", Required, Line),
                ("Descrição do pedido", "--description", Text, Editor)
            ]
        );
        assert_eq!(
            summary(StageType::PoDiscussion),
            [("Assunto para discutir", "--title", Required, Editor)]
        );
        assert_eq!(
            summary(StageType::PoJira),
            [
                ("Link do ticket no Jira", "--jira-link", Required, Line),
                (
                    "Descrição extra (opcional: editor vazio não envia nada)",
                    "--description",
                    Optional,
                    Editor
                )
            ]
        );
        assert_eq!(
            summary(StageType::PoSentry),
            [
                ("Link do issue no Sentry", "--sentry-link", Required, Line),
                (
                    "Descrição extra (opcional: editor vazio não envia nada)",
                    "--description",
                    Optional,
                    Editor
                )
            ]
        );
        assert_eq!(
            summary(StageType::PoEpicPlan),
            [
                ("ID do Jira (ex: SC-123)", "--jira-id", JiraId, Line),
                (
                    "Assunto (opcional se informar um plano existente)",
                    "--title",
                    AnyOf,
                    Editor
                ),
                (
                    "Caminho de um plano existente (opcional se informar o assunto)",
                    "--plan-path",
                    AnyOf,
                    Line
                )
            ]
        );
        assert_eq!(
            summary(StageType::TechLeader),
            [
                ("ID do Jira (ex: SC-123)", "--jira-id", JiraId, Line),
                ("Título da tarefa", "--title", Required, Line),
                ("Descrição / contexto", "--description", Text, Editor)
            ]
        );
        assert_eq!(
            summary(StageType::TechLeaderJira),
            [
                ("Link do ticket no Jira", "--jira-link", Required, Line),
                (
                    "Contexto extra (opcional: editor vazio não envia nada)",
                    "--description",
                    Optional,
                    Editor
                )
            ]
        );
        for kind in [StageType::Development, StageType::Review] {
            assert_eq!(
                summary(kind),
                [
                    ("ID do Jira (ex: SC-123)", "--jira-id", JiraId, Line),
                    (PLAN_LABEL_START, "--plan-path", Plan, Line)
                ]
            );
        }
    }

    #[test]
    fn the_id_starts_with_the_ticket_and_the_rest_empty() {
        assert_eq!(
            StageType::TechLeader.initial_values("NS-9", None),
            ["NS-9", "", ""]
        );
        assert_eq!(StageType::Review.initial_values("NS-9", None), ["NS-9", ""]);
        assert_eq!(StageType::Po.initial_values("NS-9", None), ["", ""]);
    }

    /// NS-53: the field of the Jira link (po_jira, tech_leader_jira) starts with the link, and
    /// only it; without a link it starts empty, as before.
    #[test]
    fn the_jira_link_starts_with_the_link() {
        let link = Some("https://j/browse/NS-9");
        for kind in [StageType::PoJira, StageType::TechLeaderJira] {
            assert_eq!(
                kind.initial_values("NS-9", link),
                ["https://j/browse/NS-9", ""],
                "{kind:?}"
            );
            assert_eq!(kind.initial_values("NS-9", None), ["", ""], "{kind:?}");
        }
        // The other types have no link field: the link changes nothing.
        for kind in StageType::ALL {
            if matches!(kind, StageType::PoJira | StageType::TechLeaderJira) {
                continue;
            }
            assert_eq!(
                kind.initial_values("NS-9", link),
                kind.initial_values("NS-9", None),
                "{kind:?}"
            );
        }
        assert_eq!(
            StageType::TechLeader.initial_values("NS-9", link),
            ["NS-9", "", ""]
        );
    }

    #[test]
    fn trim_read_is_the_trim_of_read() {
        assert_eq!(trim_read("  a  "), "a");
        assert_eq!(trim_read("\ta\t"), "a");
        assert_eq!(trim_read("\n a b \n"), "a b");
        // read does not take a no-break space (nor a carriage return): str::trim would.
        assert_eq!(trim_read("\u{a0}a"), "\u{a0}a");
        assert_eq!(trim_read("a\r"), "a\r");
        assert_eq!(trim_read(" \t "), "");
    }

    #[test]
    fn the_plan_label_shows_the_default_with_the_current_id() {
        let plan = StageType::Development.fields()[1];
        assert_eq!(
            field_label(&plan, " SC-7 "),
            "Arquivo do plano (opcional, Enter para usar .nick/docs/SC-7/plan.md)"
        );
        let id = StageType::Development.fields()[0];
        assert_eq!(field_label(&id, "SC-7"), "ID do Jira (ex: SC-123)");
    }

    fn values(list: &[&str]) -> Vec<String> {
        list.iter().map(|v| v.to_string()).collect()
    }

    #[test]
    fn render_args_trims_lines_keeps_editor_texts_and_omits_empty_optionals() {
        assert_eq!(
            render_args(StageType::Po, &values(&["  Título  ", "  texto\n longo  "])),
            Ok(vec![
                ("--title", "Título".to_string()),
                ("--description", "  texto\n longo  ".to_string())
            ])
        );
        assert_eq!(
            render_args(StageType::PoJira, &values(&["\thttps://j/1 ", "   "])),
            Ok(vec![("--jira-link", "https://j/1".to_string())])
        );
        assert_eq!(
            render_args(StageType::Development, &values(&[" SC-1 ", ""])),
            Ok(vec![("--jira-id", "SC-1".to_string())])
        );
        assert_eq!(
            render_args(StageType::Review, &values(&["SC-1", " outro.md "])),
            Ok(vec![
                ("--jira-id", "SC-1".to_string()),
                ("--plan-path", "outro.md".to_string())
            ])
        );
        assert_eq!(
            render_args(StageType::PoDiscussion, &values(&["\u{a0}x"])),
            Ok(vec![("--title", "\u{a0}x".to_string())])
        );
    }

    /// NS-67, D4: the rules of an editor field are the ones of `type_answers` (old bin/nick-agent):
    /// `Required` refuses what `read` leaves empty (only spaces, tabs and line breaks), `Optional`
    /// does not send it, `Text` refuses only the real empty; what is sent goes as it is.
    #[test]
    fn render_args_of_the_editor_fields_follows_the_rules_of_nick_agent() {
        assert_eq!(
            render_args(StageType::PoDiscussion, &values(&["   \n\t"])),
            Err(Refusal {
                field: 0,
                message: "Esse campo é obrigatório: Assunto para discutir.".into()
            })
        );
        assert_eq!(
            render_args(StageType::PoDiscussion, &values(&[""])),
            Err(Refusal {
                field: 0,
                message: "Esse campo é obrigatório: Assunto para discutir.".into()
            })
        );
        assert_eq!(
            render_args(StageType::PoDiscussion, &values(&[" linha 1\nlinha 2 "])),
            Ok(vec![("--title", " linha 1\nlinha 2 ".to_string())]),
            "as it is"
        );
        for kind in [
            StageType::PoJira,
            StageType::PoSentry,
            StageType::TechLeaderJira,
        ] {
            assert_eq!(
                render_args(kind, &values(&["https://j/1", "  \n"])),
                Ok(vec![(kind.fields()[0].flag, "https://j/1".to_string())]),
                "{kind:?}: only blanks are not sent"
            );
            assert_eq!(
                render_args(kind, &values(&["https://j/1", "a\nb "])),
                Ok(vec![
                    (kind.fields()[0].flag, "https://j/1".to_string()),
                    ("--description", "a\nb ".to_string())
                ]),
                "{kind:?}: as it is"
            );
        }
        // `Text` (the descriptions of PO and Tech Leader): blanks are taken, as before.
        assert_eq!(
            render_args(StageType::Po, &values(&["Título", "   "])),
            Ok(vec![
                ("--title", "Título".to_string()),
                ("--description", "   ".to_string())
            ])
        );
        assert_eq!(
            render_args(StageType::TechLeader, &values(&["NS-1", "Título", " \n"])),
            Ok(vec![
                ("--jira-id", "NS-1".to_string()),
                ("--title", "Título".to_string()),
                ("--description", " \n".to_string())
            ])
        );
    }

    #[test]
    fn render_args_refuses_the_first_bad_field() {
        assert_eq!(
            render_args(StageType::Po, &values(&["  ", ""])),
            Err(Refusal {
                field: 0,
                message: "Esse campo é obrigatório: Título do pedido.".into()
            })
        );
        assert_eq!(
            render_args(StageType::Po, &values(&["a", ""])),
            Err(Refusal {
                field: 1,
                message: "Esse campo é obrigatório: Descrição do pedido.".into()
            })
        );
        assert_eq!(
            render_args(StageType::TechLeader, &values(&[" ", "a", "b"])),
            Err(Refusal {
                field: 0,
                message: "Esse campo é obrigatório: ID do Jira (ex: SC-123).".into()
            })
        );
        for bad in ["a/b", "..", "a b", ".", "a\u{a0}b"] {
            assert_eq!(
                render_args(StageType::Development, &values(&[bad, ""])),
                Err(Refusal {
                    field: 0,
                    message: INVALID_ID_MESSAGE.into()
                }),
                "{bad:?}"
            );
        }
        assert_eq!(
            render_args(StageType::TechLeaderJira, &values(&["", "x"])),
            Err(Refusal {
                field: 0,
                message: "Esse campo é obrigatório: Link do ticket no Jira.".into()
            })
        );
    }

    /// The labels of the menu with each pair of flags, literally: the items of the `select` of
    /// `choose_type` of the old command-line script of the auto_scrum, captured before it was
    /// removed in the NS-75 (.nick/docs/NS-75/menu_choose_type_capturado.txt), where this test ran
    /// it.
    #[test]
    fn the_menu_is_the_menu_of_before() {
        let menus: [(bool, bool, &[&str]); 4] = [
            (
                false,
                false,
                &[
                    "PO - Criar ticket",
                    "PO - Conversar para definir ticket",
                    "Tech Leader - Criar plano",
                    "Desenvolvimento",
                    "Review",
                ],
            ),
            (
                true,
                false,
                &[
                    "PO - Criar ticket",
                    "PO - Conversar para definir ticket",
                    "PO - Criar ticket a partir do Jira",
                    "Tech Leader - Criar plano",
                    "Tech Leader - Criar plano a partir do Jira",
                    "Desenvolvimento",
                    "Review",
                ],
            ),
            (
                false,
                true,
                &[
                    "PO - Criar ticket",
                    "PO - Conversar para definir ticket",
                    "PO - Criar ticket a partir do Sentry",
                    "Tech Leader - Criar plano",
                    "Desenvolvimento",
                    "Review",
                ],
            ),
            (
                true,
                true,
                &[
                    "PO - Criar ticket",
                    "PO - Conversar para definir ticket",
                    "PO - Criar ticket a partir do Jira",
                    "PO - Criar ticket a partir do Sentry",
                    "Tech Leader - Criar plano",
                    "Tech Leader - Criar plano a partir do Jira",
                    "Desenvolvimento",
                    "Review",
                ],
            ),
        ];
        for (jira, sentry, expected) in menus {
            let ours: Vec<&str> = StageType::menu(jira, sentry)
                .into_iter()
                .map(StageType::label)
                .collect();
            assert_eq!(ours, expected, "jira={jira} sentry={sentry}");
        }
    }

    /// The start of the label of the plan, literally (the other labels are literal in the test of
    /// the fields above; until the NS-75 they were also looked up in the removed script).
    #[test]
    fn the_label_of_the_plan_starts_as_before() {
        assert_eq!(
            PLAN_LABEL_START,
            "Arquivo do plano (opcional, Enter para usar "
        );
    }

    // ---- the menu of an epic (NS-40) ----

    #[test]
    fn the_menu_of_an_epic_has_only_the_types_of_po_and_tech_leader() {
        use StageType::*;
        assert_eq!(EPIC_STAGES, [Stage::Po, Stage::TechLeader]);
        assert_eq!(
            StageType::epic_menu(true, true),
            [
                Po,
                PoDiscussion,
                PoJira,
                PoSentry,
                PoEpicPlan,
                TechLeader,
                TechLeaderJira
            ]
        );
        assert_eq!(
            StageType::epic_menu(true, false),
            [
                Po,
                PoDiscussion,
                PoJira,
                PoEpicPlan,
                TechLeader,
                TechLeaderJira
            ]
        );
        assert_eq!(
            StageType::epic_menu(false, true),
            [Po, PoDiscussion, PoSentry, PoEpicPlan, TechLeader]
        );
        assert_eq!(
            StageType::epic_menu(false, false),
            [Po, PoDiscussion, PoEpicPlan, TechLeader]
        );
        for (jira, sentry) in [(true, true), (true, false), (false, true), (false, false)] {
            let ticket = StageType::menu(jira, sentry);
            let epic = StageType::epic_menu(jira, sentry);
            let expected: Vec<StageType> = ticket
                .into_iter()
                .filter(|kind| !matches!(kind, Development | Review))
                .collect();
            assert_eq!(
                epic.into_iter()
                    .filter(|k| *k != PoEpicPlan)
                    .collect::<Vec<_>>(),
                expected,
                "{jira} {sentry}: the menu filtered, in its order"
            );
        }
    }

    #[test]
    fn epic_plan_requires_a_subject_or_a_path() {
        let kind = StageType::PoEpicPlan;
        assert_eq!(kind.initial_values("EPIC-1", None), ["EPIC-1", "", ""]);
        let args = |id: &str, title: &str, path: &str| {
            render_args(kind, &[id.into(), title.into(), path.into()])
        };
        for (title, path) in [("tema", ""), ("", " plano "), ("tema", " plano ")] {
            let mut expected = vec![("--jira-id", "EPIC-1".to_string())];
            if !title.is_empty() {
                expected.push(("--title", title.into()));
            }
            if !path.is_empty() {
                expected.push(("--plan-path", "plano".into()));
            }
            assert_eq!(args("EPIC-1", title, path).unwrap(), expected);
        }
        for title in ["", "  "] {
            let err = args("EPIC-1", title, " ").unwrap_err();
            assert_eq!(err.field, 1);
            assert_eq!(
                err.message,
                "Informe o assunto ou o caminho de um plano existente."
            );
        }
        assert_eq!(args("../", "", "").unwrap_err().field, 0);
    }

    #[test]
    fn the_form_of_an_epic_starts_with_its_key() {
        assert_eq!(
            StageType::TechLeader.initial_values("EPIC-1", None),
            ["EPIC-1", "", ""]
        );
        assert_eq!(
            StageType::TechLeaderJira.initial_values("EPIC-1", Some("https://j/browse/EPIC-1")),
            ["https://j/browse/EPIC-1", ""]
        );
    }
}

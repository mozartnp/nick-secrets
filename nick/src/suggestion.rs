//! Engine suggestions and their explanations in the opening dialog.

use crate::agents::Engine;
use crate::complexity::Assessment;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    Complexity(Assessment),
    OppositeOfDev(Engine),
    NoDev,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub engine: Engine,
    pub reason: Reason,
}

impl Suggestion {
    /// Returns the stored complexity status and score, or `(None, None)` for Review.
    pub(crate) fn complexity_columns(&self) -> (Option<&'static str>, Option<u8>) {
        match &self.reason {
            Reason::Complexity(Assessment::Scored { score, .. }) => (Some("scored"), Some(*score)),
            Reason::Complexity(Assessment::Missing) => (Some("missing"), None),
            Reason::Complexity(Assessment::Invalid) => (Some("invalid"), None),
            Reason::Complexity(Assessment::NoPlan) => (Some("no_plan"), None),
            Reason::OppositeOfDev(_) | Reason::NoDev => (None, None),
        }
    }
}

/// Suggests the opposite engine of the last Dev, or the preferred one when there is no Dev.
pub fn for_review(last_dev: Option<Engine>, preferred: Engine) -> Suggestion {
    let engine = match last_dev {
        Some(Engine::Claude) => Engine::Codex,
        Some(Engine::Codex) => Engine::Claude,
        None => preferred,
    };
    let reason = last_dev.map_or(Reason::NoDev, Reason::OppositeOfDev);
    Suggestion { engine, reason }
}

/// Formats the suggested engine and its reason for the opening dialog.
pub fn line(suggestion: &Suggestion) -> String {
    let engine = suggestion.engine.label();
    let reason = match &suggestion.reason {
        Reason::Complexity(Assessment::Scored {
            score,
            justification,
        }) => {
            return format!("Sugestão: {engine}, nota {score} — {justification}");
        }
        Reason::Complexity(Assessment::Missing) => "sem bloco de complexidade",
        Reason::Complexity(Assessment::Invalid) => "bloco inválido",
        Reason::Complexity(Assessment::NoPlan) => "plano não encontrado",
        Reason::OppositeOfDev(dev) => {
            return format!("Sugestão: {engine} — oposto do Dev: {}", dev.label());
        }
        Reason::NoDev => "sem agente de Dev no ticket",
    };
    format!("Sugestão: {engine} — {reason}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::complexity;

    #[test]
    fn review_suggests_and_explains_the_opposite_engine_or_claude() {
        use Engine::{Claude, Codex};

        for (last, engine, reason, expected) in [
            (
                Some(Claude),
                Codex,
                Reason::OppositeOfDev(Claude),
                "Sugestão: Codex — oposto do Dev: Claude",
            ),
            (
                Some(Codex),
                Claude,
                Reason::OppositeOfDev(Codex),
                "Sugestão: Claude — oposto do Dev: Codex",
            ),
            (
                None,
                Claude,
                Reason::NoDev,
                "Sugestão: Claude — sem agente de Dev no ticket",
            ),
        ] {
            let suggestion = for_review(last, Engine::Claude);
            assert_eq!(suggestion, Suggestion { engine, reason });
            assert_eq!(line(&suggestion), expected);
            assert_eq!(suggestion.complexity_columns(), (None, None));
        }
    }

    #[test]
    fn development_suggestions_keep_the_complexity_columns() {
        for (assessment, status, score) in [
            (
                complexity::Assessment::Scored {
                    score: 4,
                    justification: "três arquivos".into(),
                },
                "scored",
                Some(4),
            ),
            (complexity::Assessment::Missing, "missing", None),
            (complexity::Assessment::Invalid, "invalid", None),
            (complexity::Assessment::NoPlan, "no_plan", None),
        ] {
            assert_eq!(
                complexity::suggest(assessment).complexity_columns(),
                (Some(status), score)
            );
        }
    }
}

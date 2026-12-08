//! The Tech Leader plan's complexity section and its development engine suggestion (NS-71).
//! This module parses plan bytes, chooses the suggested engine and formats the explanation.

use crate::agents::Engine;

/// The single threshold for suggesting Codex, including the upper bound.
pub const CODEX_MAX_SCORE: u8 = 6;

pub const HEADING: &str = "## Complexidade";
pub const LABELS: [&str; 8] = [
    "Arquivos afetados",
    "Migração",
    "Dependência nova",
    "Área sensível",
    "Testes na área",
    "Pontos em aberto",
    "Nota",
    "Justificativa",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Assessment {
    Scored { score: u8, justification: String },
    Missing,
    Invalid,
    NoPlan,
}

/// Reads the unique complexity section outside Markdown code fences.
pub fn parse(plan: &[u8]) -> Assessment {
    let Ok(plan) = std::str::from_utf8(plan) else {
        return Assessment::Invalid;
    };
    let mut fence = None;
    let mut found = false;
    let mut in_section = false;
    let mut values = [None; LABELS.len()];
    for line in plan.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let is_heading = line.starts_with("# ") || line.starts_with("## ");
        let line = line.trim_end_matches(' ');
        let indented = line.trim_start_matches(' ');
        let fence_line = if line.len() - indented.len() <= 3 {
            fence_marker(indented)
        } else {
            None
        };
        if let Some((marker, length)) = fence {
            if let Some((closing, count, tail)) = fence_line
                && closing == marker
                && count >= length
                && tail.trim().is_empty()
            {
                fence = None;
            }
            continue;
        }
        if let Some((marker, length, _)) = fence_line {
            fence = Some((marker, length));
            continue;
        }
        if line == HEADING {
            if found {
                return Assessment::Invalid;
            }
            found = true;
            in_section = true;
            continue;
        }
        if is_heading {
            in_section = false;
        }
        if !in_section || line.trim().is_empty() {
            continue;
        }
        let Some((label, value)) = line
            .strip_prefix("- ")
            .and_then(|line| line.split_once(": "))
        else {
            return Assessment::Invalid;
        };
        let Some(index) = LABELS.iter().position(|&known| known == label) else {
            return Assessment::Invalid;
        };
        if value.trim().is_empty() || values[index].replace(value).is_some() {
            return Assessment::Invalid;
        }
    }
    if !found {
        return Assessment::Missing;
    }
    let [
        Some(_),
        Some(_),
        Some(_),
        Some(_),
        Some(_),
        Some(_),
        Some(score),
        Some(justification),
    ] = values
    else {
        return Assessment::Invalid;
    };
    let score = match score.as_bytes() {
        [digit @ b'0'..=b'9'] => digit - b'0',
        b"10" => 10,
        _ => return Assessment::Invalid,
    };
    if justification.chars().any(char::is_control) || justification.chars().count() > 200 {
        return Assessment::Invalid;
    }
    Assessment::Scored {
        score,
        justification: justification.into(),
    }
}

fn fence_marker(line: &str) -> Option<(u8, usize, &str)> {
    let marker = *line.as_bytes().first()?;
    if !matches!(marker, b'`' | b'~') {
        return None;
    }
    let length = line.bytes().take_while(|&byte| byte == marker).count();
    (length >= 3).then(|| (marker, length, &line[length..]))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub engine: Engine,
    pub assessment: Assessment,
}

impl Assessment {
    pub(crate) fn status_and_score(&self) -> (&'static str, Option<u8>) {
        match self {
            Self::Scored { score, .. } => ("scored", Some(*score)),
            Self::Missing => ("missing", None),
            Self::Invalid => ("invalid", None),
            Self::NoPlan => ("no_plan", None),
        }
    }
}

/// Chooses the suggested engine for the plan assessment.
pub fn suggest(assessment: Assessment) -> Suggestion {
    let engine = match assessment {
        Assessment::Scored { score, .. } if score <= CODEX_MAX_SCORE => Engine::Codex,
        _ => Engine::Claude,
    };
    Suggestion { engine, assessment }
}

/// Formats the suggestion with the score and justification or the fallback reason.
pub fn line(suggestion: &Suggestion) -> String {
    let engine = suggestion.engine.label();
    let reason = match &suggestion.assessment {
        Assessment::Scored {
            score,
            justification,
        } => {
            return format!("Sugestão: {engine}, nota {score} — {justification}");
        }
        Assessment::Missing => "sem bloco de complexidade",
        Assessment::Invalid => "bloco inválido",
        Assessment::NoPlan => "plano não encontrado",
    };
    format!("Sugestão: {engine} — {reason}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: &str = "## Complexidade
- Arquivos afetados: 3
- Migração: aditiva
- Dependência nova: não
- Área sensível: nenhuma
- Testes na área: sim
- Pontos em aberto: 0
- Nota: 4
- Justificativa: três arquivos";

    #[test]
    fn parses_valid_sections() {
        for score in [0, 4, 10] {
            let plan = PLAN.replace("Nota: 4", &format!("Nota: {score}"));
            let expected = Assessment::Scored {
                score,
                justification: "três arquivos".into(),
            };
            assert_eq!(parse(plan.as_bytes()), expected);
            assert_eq!(parse(plan.replace('\n', "  \r\n").as_bytes()), expected);
            assert_eq!(
                parse(format!("{plan}\n## Anexo\nTexto").as_bytes()),
                expected
            );
            let reordered = plan
                .lines()
                .rev()
                .take(LABELS.len())
                .collect::<Vec<_>>()
                .join("\n");
            assert_eq!(
                parse(format!("## Complexidade\n{reordered}").as_bytes()),
                expected
            );
        }
    }

    #[test]
    fn accepts_the_justification_limit_and_a_final_carriage_return() {
        let justification = "é".repeat(200);
        let plan = PLAN.replace("três arquivos", &justification);
        assert_eq!(
            parse(format!("{plan}\r").as_bytes()),
            Assessment::Scored {
                score: 4,
                justification
            }
        );
    }

    #[test]
    fn rejects_malformed_sections() {
        for score in ["11", "-1", "+1", "05", "4/10", "4.5", "", "４"] {
            assert_eq!(
                parse(
                    PLAN.replace("Nota: 4", &format!("Nota: {score}"))
                        .as_bytes()
                ),
                Assessment::Invalid
            );
        }
        for plan in [
            format!("{PLAN}\n## Complexidade"),
            format!("{PLAN}\n- Nota: 4"),
            format!("{PLAN}\ntexto solto"),
            format!("{PLAN}\n#"),
            format!("{PLAN}\n##"),
            PLAN.replace("- Nota: 4\n", ""),
            PLAN.replace("Nota:", "nota:"),
            PLAN.replace("três arquivos", "foo\tbar"),
            PLAN.replace("três arquivos", &"é".repeat(201)),
        ] {
            assert_eq!(parse(plan.as_bytes()), Assessment::Invalid);
        }
        assert_eq!(parse(&[0xff, 0xfe, 0xaa, 0x00]), Assessment::Invalid);
    }

    #[test]
    fn ignores_examples_in_fences() {
        for marker in ["```", "~~~", "````"] {
            let example = format!("{marker}md\n{PLAN}\n{marker}");
            assert_eq!(parse(example.as_bytes()), Assessment::Missing);
            assert_eq!(
                parse(format!("{example}\n{PLAN}").as_bytes()),
                parse(PLAN.as_bytes())
            );
        }
        for plan in ["#", "#\n##\n###", "~~~\n## Complexidade", "sem título"] {
            assert_eq!(parse(plan.as_bytes()), Assessment::Missing);
        }
    }
}

#[cfg(test)]
mod suggestion_tests {
    use super::*;
    use crate::agents::Engine;

    #[test]
    fn suggests_by_score_and_explains_fallbacks() {
        assert_eq!(CODEX_MAX_SCORE, 6);
        for (score, engine) in [
            (0, Engine::Codex),
            (6, Engine::Codex),
            (7, Engine::Claude),
            (10, Engine::Claude),
        ] {
            let suggestion = suggest(Assessment::Scored {
                score,
                justification: "três arquivos".into(),
            });
            assert_eq!(suggestion.engine, engine);
            assert_eq!(
                line(&suggestion),
                format!("Sugestão: {}, nota {score} — três arquivos", engine.label())
            );
        }
        for (assessment, reason) in [
            (Assessment::Missing, "sem bloco de complexidade"),
            (Assessment::Invalid, "bloco inválido"),
            (Assessment::NoPlan, "plano não encontrado"),
        ] {
            let suggestion = suggest(assessment);
            assert_eq!(suggestion.engine, Engine::Claude);
            assert_eq!(line(&suggestion), format!("Sugestão: Claude — {reason}"));
        }
    }
}

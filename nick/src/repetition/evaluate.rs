//! Blind assessment, one saved Markdown form per successful run.
use super::{
    OUTPUT_FILE, case,
    judge::{Mark, redact},
    round::{Clock, Terminal, iso_utc, project_key},
};
use crate::{
    db::Db,
    editor::{EditorOutcome, EditorRunner},
};
use std::path::Path;

pub fn parse_form(
    text: &str,
    criteria: usize,
    findings: usize,
    defects: usize,
) -> Result<(Vec<Mark>, String), Vec<String>> {
    let mut errors = vec![];
    let mut section = "";
    let mut marks = vec![];
    let mut note = vec![];
    let mut seen = std::collections::BTreeSet::new();
    for line in text.lines() {
        if line == "## Saída" {
            break;
        }
        if line.starts_with("## ") {
            section = line;
            continue;
        }
        if section == "## Observação" {
            if line != "(opcional)" {
                note.push(line);
            }
            continue;
        }
        let (item, title, max) = match section {
            "## Critérios" => ("criterion", "critério", criteria),
            "## Problemas apontados pela saída" => ("finding", "problema", findings),
            _ => continue,
        };
        let Some(rest) = line.strip_prefix("- [") else {
            continue;
        };
        let Some((check, n)) = rest
            .split_once("] ")
            .and_then(|(v, s)| Some((v, s.split_once('.')?.0.parse::<usize>().ok()?)))
        else {
            errors.push(format!("Número de {title} inválido."));
            continue;
        };
        if !(1..=max).contains(&n) || !seen.insert((item, n)) {
            errors.push(format!("Número de {title} repetido ou fora da lista."));
            continue;
        }
        let (value, defect) = match (item, check) {
            ("criterion", "x" | "X") => ("met", None),
            ("criterion", " ") => ("unmet", None),
            ("finding", "F") => ("false_alarm", None),
            ("finding", "R") => ("real_unlisted", None),
            ("finding", s) if s.parse::<usize>().is_ok_and(|d| (1..=defects).contains(&d)) => {
                ("known", s.parse().ok())
            }
            _ => {
                errors.push(format!("Marca inválida no {title} {n}."));
                continue;
            }
        };
        marks.push(Mark {
            item,
            number: n,
            value,
            defect,
            reason: None,
        });
    }
    if seen.len() != criteria + findings {
        errors.push("Faltam itens numerados.".into());
    }
    if errors.is_empty() {
        Ok((marks, note.join("\n").trim().into()))
    } else {
        Err(errors)
    }
}

fn form(
    label: &str,
    case: &str,
    kind: &str,
    criteria: &[String],
    defects: &[String],
    output: &str,
    terms: &[String],
) -> (String, usize) {
    let mut text = format!(
        "<!-- nick-avaliacao: saída {label} (não altere esta linha nem os números) -->\n# Saída {label} · caso {case} ({kind})\n\n## Critérios\nMarque com [x] os critérios que a saída atende.\n"
    );
    for (i, c) in criteria.iter().enumerate() {
        text.push_str(&format!("- [ ] {}. {}\n", i + 1, redact(c, terms)));
    }
    let mut count = 0;
    if kind == "review" {
        text.push_str("\n## Problemas apontados pela saída\nTroque o ? pelo número do defeito conhecido, F (alarme falso) ou R (real, não listado).\n");
        for d in crate::docs::review_defects(output.as_bytes()) {
            count += 1;
            text.push_str(&format!(
                "- [?] {count}. ({}) {}\n",
                d.severity.label(),
                redact(&d.text, terms)
            ));
        }
        text.push_str("\n## Defeitos conhecidos\n");
        for (i, d) in defects.iter().enumerate() {
            text.push_str(&format!("{}. {}\n", i + 1, redact(d, terms)));
        }
    }
    text.push_str("\n## Observação\n(opcional)\n\n## Saída\n");
    text.push_str(&redact(output, terms));
    (text, count)
}

pub fn evaluate(
    db: &Db,
    project: &Path,
    name: &str,
    term: &mut dyn Terminal,
    clock: &dyn Clock,
    interactive: bool,
    editor: &mut dyn EditorRunner,
) -> i32 {
    if !interactive {
        term.fail("A avaliação exige um terminal.\n");
        return 1;
    }
    match assess(db, project, name, term, clock, editor) {
        Ok(()) => 0,
        Err(e) => {
            term.fail(&format!("Não consegui avaliar o caso: {e}.\n"));
            1
        }
    }
}
fn assess(
    db: &Db,
    project: &Path,
    name: &str,
    term: &mut dyn Terminal,
    clock: &dyn Clock,
    editor: &mut dyn EditorRunner,
) -> Result<(), String> {
    let key = project_key(project);
    let current = case::load(project, name)
        .map_err(|_| "caso ausente ou inválido")?
        .0;
    let db_error = |_: rusqlite::Error| "falha no banco de avaliações";
    let mut rounds = db
        .repetition_pending(&key, name)
        .map_err(db_error)?
        .into_iter()
        .peekable();
    if rounds.peek().is_none() {
        term.print("Nenhuma rodada pendente.\n");
    }
    while let Some(r) = rounds.next() {
        if r.status == "running" {
            return Err("a rodada ainda está em execução ou foi interrompida".into());
        }
        if current.fingerprint != r.fingerprint {
            if r.criteria.is_none() {
                return Err("o caso mudou e a rodada antiga não tem critérios gravados".into());
            }
            term.print("O caso mudou. A avaliação usa os critérios gravados na rodada.\n");
        }
        let criteria = r
            .criteria
            .unwrap_or_else(|| case::criteria_items(&current.criteria));
        let defects = r.defects.unwrap_or_else(|| current.defects.clone());
        db.repetition_prepare_evaluation(r.id, &criteria, &defects)
            .map_err(db_error)?;
        let Some(round) = db
            .repetition_pending_round(&key, name, r.id)
            .map_err(db_error)?
        else {
            continue;
        };
        let terms = db.repetition_terms(r.id).map_err(db_error)?;
        let total = round.runs.len();
        let mut done = round.runs.iter().filter(|x| !x.analyst.is_empty()).count();
        let date = round.started.get(..10).unwrap_or("data desconhecida");
        term.print(&format!(
            "Rodada de {date} · {done} de {total} saídas avaliadas\n"
        ));
        for run in round.runs.iter().filter(|x| x.analyst.is_empty()) {
            let output = std::fs::read_to_string(Path::new(&run.dir).join(OUTPUT_FILE))
                .map_err(|_| format!("saída {} indisponível", run.label))?;
            let (mut text, count) = form(
                &run.label,
                name,
                &round.kind,
                &criteria,
                &defects,
                &output,
                &terms,
            );
            loop {
                let EditorOutcome::Text(answer) =
                    editor.edit(&format!("Saída {}", run.label), &text)
                else {
                    term.print(&format!("Avaliação pausada: {done} de {total} saídas. Rode de novo para continuar.\n"));
                    return Ok(());
                };
                match parse_form(&answer, criteria.len(), count, defects.len()) {
                    Err(errors) => {
                        text = format!(
                            "{}\n\n{}",
                            errors.join("\n"),
                            answer.trim_start_matches('\n')
                        );
                    }
                    Ok((marks, note)) => {
                        db.repetition_save_evaluation(run.id, &marks, &iso_utc(clock.now()), &note)
                            .map_err(db_error)?;
                        done += 1;
                        break;
                    }
                }
            }
        }
        term.print(&format!(
            "Rodada avaliada. Rode \"nick repeticao <projeto> {name} resultado\".\n"
        ));
        if rounds.peek().is_some()
            && !matches!(
                term.ask("Avaliar a próxima rodada? [s/N] ").as_deref(),
                Some("s" | "S" | "sim" | "Sim")
            )
        {
            break;
        }
    }
    Ok(())
}
pub struct Editor(pub std::ffi::OsString);
impl EditorRunner for Editor {
    fn edit(&mut self, label: &str, text: &str) -> EditorOutcome {
        crate::editor::run_editor(&self.0, label, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn form_validates_numbers_and_ignores_output() {
        let text = "## Critérios\n- [x] 1. ok\n- [ ] 2. no\n## Problemas apontados pela saída\n- [2] 1. a\n- [F] 2. b\n- [R] 3. c\n## Observação\nnota\n## Saída\n- [x] 9. ignored";
        let (marks, note) = parse_form(text, 2, 3, 2).unwrap();
        assert_eq!(note, "nota");
        assert_eq!(
            marks.iter().map(|m| m.value).collect::<Vec<_>>(),
            ["met", "unmet", "known", "false_alarm", "real_unlisted"]
        );
        for bad in ["[?]", "[0]", "[3]", "[x]"] {
            assert!(parse_form(&text.replace("[2]", bad), 2, 3, 2).is_err());
        }
        assert!(parse_form(&text.replace("[ ] 2.", "[ ] 1."), 2, 3, 2).is_err());
        assert!(parse_form("", 2, 3, 2).is_err());
    }
}

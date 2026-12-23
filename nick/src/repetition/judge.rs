//! Fixed judge of a controlled repetition.
use super::case;
use crate::{
    agents::Engine,
    config::scan_keys,
    prompt::JUDGE_TEMPLATE,
    variants::{self, key},
};
use std::{fs, path::Path};

#[derive(Debug, Clone)]
pub struct Judge {
    pub engine: Engine,
    pub model: String,
    pub effort: String,
    pub template: String,
}
impl Judge {
    pub fn fingerprint(&self) -> String {
        variants::fnv1a(
            [self.engine.key(), &self.model, &self.effort, &self.template].map(str::as_bytes),
        )
    }
}

pub fn parse(bytes: &[u8], template: &str) -> Result<Judge, Vec<String>> {
    let keys = [key("ENGINE"), key("MODEL"), key("EFFORT")];
    let loaded = scan_keys(&keys, b"juiz.conf", bytes).0;
    let get = |field: &str| {
        loaded
            .values
            .iter()
            .find(|(k, _)| *k == field)
            .and_then(|(_, v)| std::str::from_utf8(v).ok())
            .unwrap_or_default()
    };
    let engine = variants::engine_named(get("ENGINE"));
    let model = get("MODEL");
    let effort = get("EFFORT");
    let mut errors = Vec::new();
    if !loaded.warnings.is_empty() {
        errors.push("juiz.conf: use linhas no formato KEY=\"valor\".".into());
    }
    for (field, valid) in [
        ("ENGINE", engine.is_some()),
        ("MODEL", !model.is_empty() && variants::valid_model(model)),
        (
            "EFFORT",
            !effort.is_empty() && engine.is_none_or(|e| variants::valid_effort(e, effort)),
        ),
    ] {
        if !valid {
            errors.push(format!("juiz.conf: {field} ausente ou inválido."));
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(Judge {
        engine: engine.unwrap(),
        model: model.into(),
        effort: effort.into(),
        template: template.into(),
    })
}
pub fn load(project: &Path) -> Result<Option<Judge>, Vec<String>> {
    let root = project.join(case::CASES_DIR);
    let read = |name: &str| match fs::read_to_string(root.join(name)) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(vec![format!("Não consegui ler {name}: {e}.")]),
    };
    let Some(conf) = read("juiz.conf")? else {
        return Ok(None);
    };
    let template = read("juiz.md")?;
    parse(
        conf.as_bytes(),
        template.as_deref().unwrap_or(JUDGE_TEMPLATE),
    )
    .map(Some)
}
/// Match the longest participant name first. Never scan the replacement text.
pub fn redact(text: &str, terms: &[String]) -> String {
    let mut terms: Vec<_> = terms.iter().filter(|t| !t.is_empty()).collect();
    terms.sort_by_key(|t| std::cmp::Reverse(t.len()));
    let mut result = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(term) = terms.iter().find(|t| {
            rest.get(..t.len())
                .is_some_and(|part| part.eq_ignore_ascii_case(t))
        }) {
            result.push_str("[oculto]");
            rest = &rest[term.len()..];
        } else {
            let ch = rest.chars().next().unwrap();
            result.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }
    result
}

impl Judge {
    pub fn render(
        &self,
        kind: &str,
        criteria: &[String],
        defects: &[String],
        output: &str,
        terms: &[String],
    ) -> String {
        let findings = if kind == "review" {
            crate::docs::review_defects(output.as_bytes())
                .into_iter()
                .map(|d| d.text)
                .collect::<Vec<_>>()
        } else {
            vec![]
        };
        crate::prompt::judge(
            &self.template,
            kind,
            criteria,
            defects,
            &findings,
            |text| redact(text, terms),
            output,
        )
    }
}
pub const SCHEMA: &str = r#"{
"type":"object","additionalProperties":false,"required":["criterios","achados"],
"properties":{
 "criterios":{"type":"array","items":{"type":"object","additionalProperties":false,
 "required":["n","atende","motivo"],"properties":{"n":{"type":"integer"},"atende":{"type":"boolean"},"motivo":{"type":"string"}}}},
 "achados":{"type":"array","items":{"type":"object","additionalProperties":false,
 "required":["n","defeito","motivo"],"properties":{"n":{"type":"integer"},"defeito":{"type":["integer","null"]},"motivo":{"type":"string"}}}}
}}"#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub item: &'static str,
    pub number: usize,
    pub value: &'static str,
    pub defect: Option<usize>,
    pub reason: Option<String>,
}

const INVALID: &str = "resposta do juiz inválida";
pub fn response(
    json: &serde_json::Value,
    criteria: usize,
    findings: usize,
    defects: usize,
) -> Result<Vec<Mark>, &'static str> {
    if json.as_object().is_none_or(|obj| obj.len() != 2) {
        return Err(INVALID);
    }
    let mut marks = Vec::new();
    for (key, item, count) in [
        ("criterios", "criterion", criteria),
        ("achados", "finding", findings),
    ] {
        let rows = json[key]
            .as_array()
            .filter(|r| r.len() == count)
            .ok_or(INVALID)?;
        let mut ordered = vec![None; count];
        for row in rows {
            if row.as_object().is_none_or(|obj| obj.len() != 3) {
                return Err(INVALID);
            }
            let number = usize::try_from(row["n"].as_u64().ok_or(INVALID)?).map_err(|_| INVALID)?;
            if !(1..=count).contains(&number) || ordered[number - 1].is_some() {
                return Err(INVALID);
            }
            let (value, defect) = if item == "criterion" {
                (
                    if row["atende"].as_bool().ok_or(INVALID)? {
                        "met"
                    } else {
                        "unmet"
                    },
                    None,
                )
            } else {
                let d = row.get("defeito").ok_or(INVALID)?;
                if d.is_null() {
                    ("unmatched", None)
                } else {
                    let n = usize::try_from(d.as_u64().ok_or(INVALID)?).map_err(|_| INVALID)?;
                    if !(1..=defects).contains(&n) {
                        return Err(INVALID);
                    }
                    ("known", Some(n))
                }
            };
            ordered[number - 1] = Some(Mark {
                item,
                number,
                value,
                defect,
                reason: Some(row["motivo"].as_str().ok_or(INVALID)?.into()),
            });
        }
        marks.extend(ordered.into_iter().flatten());
    }
    Ok(marks)
}

pub(super) fn tool_free(stdout: &[u8]) -> bool {
    let mut completed = false;
    for line in stdout.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        let Ok(event) = serde_json::from_slice::<serde_json::Value>(line) else {
            return false;
        };
        match event["type"].as_str() {
            Some("thread.started" | "turn.started") => {}
            Some("turn.completed") => completed = true,
            Some("item.started" | "item.completed" | "item.updated")
                if matches!(
                    event["item"]["type"].as_str(),
                    Some("agent_message" | "reasoning")
                ) => {}
            _ => return false,
        }
    }
    completed
}

#[allow(clippy::too_many_arguments)]
pub fn run(
    runner: &super::Runner,
    judge: &Judge,
    case: &case::Case,
    terms: &[String],
    conf: &[u8],
    session_id: &str,
    dir: &Path,
    timeout: std::time::Duration,
) -> (super::Ran, Vec<Mark>) {
    use super::RunResult;
    let mut ran = super::Ran {
        result: RunResult::Ok,
        prompt_fingerprint: String::new(),
        measure: Default::default(),
        warnings: vec![],
    };
    let result = (|| -> Result<Vec<Mark>, String> {
        let output = fs::read_to_string(dir.join(super::OUTPUT_FILE))
            .map_err(|e| format!("erro ao ler a saída: {e}"))?;
        let criteria = case::criteria_items(&case.criteria);
        let findings = if case.kind.key() == "review" {
            crate::docs::review_defects(output.as_bytes()).len()
        } else {
            0
        };
        let prompt = judge.render(case.kind.key(), &criteria, &case.defects, &output, terms);
        let json = super::judge_call(
            runner,
            judge,
            conf,
            session_id,
            &dir.join("juiz"),
            timeout,
            &prompt,
            &mut ran,
        )?;
        if ran.result != RunResult::Ok {
            return Ok(vec![]);
        }
        response(&json, criteria.len(), findings, case.defects.len()).map_err(str::to_owned)
    })();
    let marks = result.unwrap_or_else(|e| {
        ran.result = RunResult::Failed(e);
        vec![]
    });
    (ran, marks)
}

#[cfg(test)]
mod tests {
    #[test]
    fn structured_response_requires_every_item_once() {
        let valid = serde_json::json!({"criterios":[{"n":2,"atende":false,"motivo":"b"},{"n":1,"atende":true,"motivo":"a"}],"achados":[{"n":1,"defeito":1,"motivo":"c"},{"n":2,"defeito":null,"motivo":"d"}]});
        let marks = response(&valid, 2, 2, 1).unwrap();
        assert_eq!(
            marks.iter().map(|m| m.value).collect::<Vec<_>>(),
            ["met", "unmet", "known", "unmatched"]
        );
        assert_eq!(marks[2].defect, Some(1));
        for (key, field, n) in [
            ("criterios", "n", 1),
            ("achados", "n", 3),
            ("achados", "defeito", 0),
            ("achados", "defeito", 2),
        ] {
            let mut bad = valid.clone();
            bad[key][0][field] = n.into();
            assert!(response(&bad, 2, 2, 1).is_err());
        }
        assert!(response(&valid, 3, 2, 1).is_err());
        assert!(response(&valid, 2, 1, 1).is_err());
        assert!(response(&serde_json::json!({}), 0, 0, 0).is_err());
        assert!(serde_json::from_str::<serde_json::Value>(SCHEMA).is_ok());
    }
    #[test]
    fn criteria_are_top_level_items() {
        assert_eq!(
            case::criteria_items(
                "# Título\nReferência: fora\n1. primeiro\n   continua\n- [ ] segundo\n* terceiro\nfora"
            ),
            ["primeiro continua", "segundo", "terceiro"]
        );
        assert!(case::criteria_items("texto solto").is_empty());
    }
    #[test]
    fn judge_distinguishes_the_current_run_from_future_requirements() {
        let judge = parse(CONF.as_bytes(), JUDGE_TEMPLATE).unwrap();
        let text = judge.render(
            "po",
            &["Não pergunta nada.".into(), "Não grava no Jira.".into()],
            &[],
            "O futuro agente deve pedir esclarecimentos e criar o épico.",
            &[],
        );
        for rule in [
            "execução atual",
            "funcionalidade proposta",
            "perguntas ao analista",
            "gravação no Jira",
            "evidência observável",
        ] {
            assert!(text.contains(rule), "{rule}");
        }
        assert!(text.contains("O futuro agente deve pedir esclarecimentos e criar o épico."));
    }
    #[test]
    fn blind_prompt() {
        assert!(JUDGE_TEMPLATE.contains("Para po e tech_leader, devolva sempre \"achados\": []"));
        let terms = vec!["Var-A".to_string(), "Model123".to_string(), String::new()];
        assert_eq!(redact("é VAR-A model123!", &terms), "é [oculto] [oculto]!");
        let judge = parse(CONF.as_bytes(), JUDGE_TEMPLATE).unwrap();
        let prompt = judge.render(
            "po",
            &["entrega".into()],
            &[],
            "Var-A MODEL123 ${TIPO}",
            &terms,
        );
        assert!(prompt.contains("1. entrega") && prompt.contains("[oculto] [oculto] ${TIPO}"));
        for secret in ["var-a", "model123", "run-987", "/tmp/", "abc"] {
            assert!(!prompt.to_lowercase().contains(secret));
        }
    }
    use super::*;
    #[test]
    fn judge_uses_last_valid_value_and_rejects_malformed_lines() {
        let repeated = format!("{CONF}MODEL=\"xyz\"\n");
        assert_eq!(parse(repeated.as_bytes(), "a").unwrap().model, "xyz");
        let malformed = format!("{CONF}MODEL=bad\n");
        assert!(parse(malformed.as_bytes(), "a").is_err());
    }

    const CONF: &str = "ENGINE=\"codex\"\nMODEL=\"abc\"\nEFFORT=\"medium\"\n";
    #[test]
    fn fixed_definition() {
        let fp = |s: &str, t: &str| parse(s.as_bytes(), t).unwrap().fingerprint();
        let id = fp(CONF, "a");
        assert_eq!(id, fp(CONF, "a"));
        assert_ne!(id, fp(CONF, "ab"));
        for (field, value) in [("codex", "claude"), ("abc", "xyz"), ("medium", "low")] {
            assert_ne!(id, fp(&CONF.replace(field, value), "a"));
            for bad in ["", "bad value"] {
                assert!(parse(CONF.replace(field, bad).as_bytes(), "a").is_err());
            }
        }
        assert!(parse(b"", "a").is_err());
    }
    #[test]
    fn overrides_are_not_cases() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path();
        let root = project.join(case::CASES_DIR);
        fs::create_dir_all(&root).unwrap();
        assert!(load(project).unwrap().is_none());
        fs::write(root.join("juiz.conf"), CONF).unwrap();
        assert_eq!(load(project).unwrap().unwrap().template, JUDGE_TEMPLATE);
        fs::write(root.join("juiz.md"), "custom").unwrap();
        assert_eq!(load(project).unwrap().unwrap().template, "custom");
        assert!(case::list(project).unwrap().is_empty());
    }
}

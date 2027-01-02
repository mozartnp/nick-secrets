//! Per-stage engine settings, shared by the form and the launcher.
use crate::{
    agents::{Engine, Stage},
    paths::printable,
    variants::{self, Applied},
};
use std::collections::BTreeMap;
pub const MODELS_KEY: &str = "STAGE_MODELS";
pub const EFFORTS_KEY: &str = "STAGE_EFFORTS";
pub fn parse(key: &'static str, value: &[u8]) -> Result<BTreeMap<(Stage, Engine), String>, String> {
    let mut settings = BTreeMap::new();
    for raw in value.split(|b| *b == b';') {
        let invalid = || {
            format!(
                "{}: entrada inválida «{}». Corrija na configuração do projeto (c).",
                key,
                printable(&String::from_utf8_lossy(raw)).replace('�', "?")
            )
        };
        let entry = std::str::from_utf8(raw).map_err(|_| invalid())?;
        if entry.chars().any(char::is_control) {
            return Err(invalid());
        }
        if entry.trim().is_empty() {
            continue;
        }
        let (pair, value) = entry.split_once('=').ok_or_else(invalid)?;
        let (stage, engine) = pair.split_once(':').ok_or_else(invalid)?;
        let stage = Stage::ALL
            .into_iter()
            .find(|s| s.key() == stage.trim())
            .ok_or_else(invalid)?;
        let engine = variants::engine_named(engine.trim()).ok_or_else(invalid)?;
        let value = value.trim();
        let valid = match key {
            MODELS_KEY => variants::valid_model(value),
            EFFORTS_KEY => variants::valid_effort(engine, value),
            _ => false,
        };
        if !valid || value.is_empty() || settings.insert((stage, engine), value.into()).is_some() {
            return Err(invalid());
        }
    }
    Ok(settings)
}
pub fn applied(
    models: &[u8],
    efforts: &[u8],
    stage: Stage,
    engine: Engine,
    variant: Option<Applied>,
) -> Result<Applied, String> {
    let mut result = variant.unwrap_or_default();
    for (key, bytes, field) in [
        (MODELS_KEY, models, &mut result.model),
        (EFFORTS_KEY, efforts, &mut result.effort),
    ] {
        let mut settings = parse(key, bytes)?;
        if field.is_empty() {
            *field = settings.remove(&(stage, engine)).unwrap_or_default();
        }
    }
    Ok(result)
}
pub fn project(
    project: &std::path::Path,
    stage: Stage,
    engine: Engine,
    variant: Option<Applied>,
) -> Result<Option<Applied>, String> {
    let value = |key| crate::config::project_value(project, key).unwrap_or_default();
    let run = applied(
        &value(MODELS_KEY),
        &value(EFFORTS_KEY),
        stage,
        engine,
        variant,
    )?;
    Ok((!run.model.is_empty() || !run.effort.is_empty()).then_some(run))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings() {
        for bad in [
            "review:codex",
            "review=high",
            "review:codex=",
            "reviw:codex=high",
            "Review:codex=high",
            "review:gpt=high",
            "review:claude=ultra",
            "review:codex=high;review:codex=high",
        ] {
            let error = parse(EFFORTS_KEY, bad.as_bytes()).unwrap_err();
            assert!(
                error.contains(EFFORTS_KEY)
                    && error.contains(bad.split(';').next().unwrap())
                    && error.contains("Corrija")
            );
        }
        for bad in [b"po:claude=\xff".as_slice(), b"po:claude=\x1b"] {
            assert!(parse(MODELS_KEY, bad).unwrap_err().contains('?'));
        }
        for (name, ok) in [
            ("á".repeat(80), true),
            ("a".repeat(81), false),
            ("a b".into(), false),
            ("a:b=c".into(), true),
        ] {
            assert_eq!(
                parse(MODELS_KEY, format!("po:claude={name}").as_bytes()).is_ok(),
                ok
            );
        }
        let run = |m: &[u8], e: &[u8], v| applied(m, e, Stage::Review, Engine::Codex, v).unwrap();
        assert_eq!(run(b" ; ;", b"", None), Applied::default());
        let models = b" review : codex = a:b=c ;";
        let efforts = b"review:codex=ultra";
        assert_eq!(run(models, efforts, None).model, "a:b=c");
        assert_eq!(
            run(
                models,
                efforts,
                Some(Applied {
                    model: "v".into(),
                    effort: String::new()
                })
            ),
            Applied {
                model: "v".into(),
                effort: "ultra".into()
            }
        );
    }
}

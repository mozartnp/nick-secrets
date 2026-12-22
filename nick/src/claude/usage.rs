use crate::usage::{Call, Reading, field, number, timestamp};
use std::{fs, path::Path};
fn scan(r: &mut Reading, path: &Path, subagent: bool) {
    r.scan(
        path,
        &[
            "\"user\"",
            "\"assistant\"",
            "\"agent-name\"",
            "\"continued-in\"",
        ],
        |r, v| {
            if !subagent && v["type"] == "user" {
                let content = &v["message"]["content"];
                let text = match content {
                    serde_json::Value::String(text) => {
                        Some(std::borrow::Cow::Borrowed(text.as_str()))
                    }
                    serde_json::Value::Array(blocks)
                        if blocks.iter().any(|b| b["type"] != "tool_result") =>
                    {
                        Some(std::borrow::Cow::Owned(
                            blocks
                                .iter()
                                .filter(|b| b["type"] == "text")
                                .filter_map(|b| b["text"].as_str())
                                .collect::<String>(),
                        ))
                    }
                    _ => None,
                };
                if let Some(text) = text {
                    let interrupt = text.starts_with("[Request interrupted");
                    if interrupt || v["origin"]["kind"] == "human" {
                        r.turn(timestamp(&v)?, interrupt);
                    }
                }
            }
            if !subagent && v["type"] == "agent-name" {
                r.named = field(&v["agentName"]).and_then(crate::usage::parse_name);
            }
            if !subagent
                && v["type"] == "continued-in"
                && field(&v["sessionId"]) == path.file_stem().and_then(|s| s.to_str())
            {
                r.next = field(&v["continuedInSessionId"])
                    .filter(|id| crate::launch::is_session_id(id.as_bytes()))
                    .map(String::from);
            }
            if field(&v["type"])? != "assistant" {
                return Some(());
            }
            let m = &v["message"];
            let model = field(&m["model"]);
            if model == Some("<synthetic>") {
                return Some(());
            }
            let key = field(&m["id"])?;
            let at = timestamp(&v)?;
            let u = &m["usage"];
            let input_new = number(&u["input_tokens"]);
            let cache_write = number(&u["cache_creation_input_tokens"]);
            let cache_read = number(&u["cache_read_input_tokens"]);
            let output = number(&u["output_tokens"]);
            let context =
                input_new.and_then(|n| n.checked_add(cache_write?)?.checked_add(cache_read?));
            if context.is_none() || output.is_none() {
                r.invalid()
            }
            let c = r.calls.entry(key.into()).or_insert_with(|| Call {
                at: at.into(),
                model: model.map(String::from),
                input_new,
                cache_write,
                cache_read,
                output,
                context,
                subagent,
            });
            c.input_new = c.input_new.max(input_new);
            c.cache_write = c.cache_write.max(cache_write);
            c.cache_read = c.cache_read.max(cache_read);
            c.output = c.output.max(output);
            c.context = c
                .input_new
                .and_then(|n| n.checked_add(c.cache_write?)?.checked_add(c.cache_read?));
            Some(())
        },
    )
}
pub fn read(path: &Path) -> Reading {
    let mut r = Reading::default();
    scan(&mut r, path, false);
    let dir = path.with_extension("").join("subagents");
    match fs::read_dir(dir) {
        Ok(files) => {
            for entry in files {
                match entry {
                    Ok(f) if f.path().extension().is_some_and(|e| e == "jsonl") => {
                        scan(&mut r, &f.path(), true)
                    }
                    Err(_) => r.invalid(),
                    _ => {}
                }
            }
        }
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => r.invalid(),
        _ => {}
    }
    r.finish()
}

pub(crate) fn stamp(path: &Path) -> std::io::Result<(i64, i64)> {
    let (mut size, mut mtime) = crate::usage::stamp(path)?;
    let dir = path.with_extension("").join("subagents");
    match fs::read_dir(dir) {
        Ok(files) => {
            for f in files {
                let file = f?.path();
                if file.extension().is_some_and(|e| e == "jsonl") {
                    let (s, t) = crate::usage::stamp(&file)?;
                    size += s;
                    mtime = mtime.max(t);
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    Ok((size, mtime))
}

pub fn quotas(path: &Path, at: &str) -> Vec<crate::usage::QuotaSample> {
    let Some(v) = fs::File::open(path)
        .ok()
        .and_then(|f| serde_json::from_reader::<_, serde_json::Value>(f).ok())
    else {
        return vec![];
    };
    [("five_hour", 300), ("seven_day", 10080)]
        .into_iter()
        .filter_map(|(key, window_minutes)| {
            let q = &v["rate_limits"][key];
            Some(crate::usage::QuotaSample {
                window_minutes,
                used_percent: q["used_percentage"].as_f64()?,
                resets_at: number(&q["resets_at"])?,
                sampled_at: at.into(),
            })
        })
        .collect()
}

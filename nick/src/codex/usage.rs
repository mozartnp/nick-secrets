use crate::usage::{Call, QuotaSample, Reading, field, number, timestamp};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Default)]
pub(crate) struct TurnIds {
    started: BTreeSet<String>,
    aborted: BTreeSet<String>,
}

pub fn read(path: &Path) -> Reading {
    read_session(path, &BTreeMap::new(), &mut BTreeMap::new())
}

pub(crate) fn read_session(
    path: &Path,
    files: &BTreeMap<String, PathBuf>,
    cache: &mut BTreeMap<PathBuf, TurnIds>,
) -> Reading {
    let mut r = Reading::default();
    let mut model = None;
    let mut first = true;
    let mut ids = TurnIds::default();
    r.scan(
        path,
        &[
            "task_started",
            "turn_aborted",
            "\"session_meta\"",
            "\"turn_context\"",
            "\"token_count\"",
        ],
        |r, v| {
            let p = &v["payload"];
            match field(&v["type"])? {
                "session_meta" if first => {
                    // A fork can contain the parent's metadata immediately after its own.
                    first = false;
                    r.session = Some(field(&p["id"])?.into());
                    r.parent = field(&p["parent_thread_id"]).map(String::from);
                    // Forks can replay older events even when the parent did not change.
                    if let Some(parent) = r.parent.as_ref().and_then(|id| files.get(id)) {
                        ids = cache
                            .entry(parent.clone())
                            .or_insert_with(|| {
                                let mut ids = TurnIds::default();
                                r.scan(parent, &["task_started", "turn_aborted"], |_, v| {
                                    if v["type"] == "event_msg" {
                                        let p = &v["payload"];
                                        if p["type"] == "task_started"
                                            && let Some(id) =
                                                field(&p["turn_attribution"]["turn_id"])
                                        {
                                            ids.started.insert(id.to_owned());
                                        }
                                        if p["type"] == "turn_aborted"
                                            && let Some(id) = field(&p["turn_id"])
                                        {
                                            ids.aborted.insert(id.to_owned());
                                        }
                                    }
                                    Some(())
                                });
                                ids
                            })
                            .clone();
                    }
                }
                "event_msg" if p["type"] == "task_started" => {
                    let a = &p["turn_attribution"];
                    if field(&a["turn_trigger"])? == "user"
                        && ids.started.insert(field(&a["turn_id"])?.to_owned())
                    {
                        r.turn(timestamp(&v)?, false);
                    }
                }
                "event_msg" if p["type"] == "turn_aborted" && p["reason"] == "interrupted" => {
                    if field(&p["turn_id"]).is_none_or(|id| ids.aborted.insert(id.to_owned())) {
                        r.turn(timestamp(&v)?, true)
                    }
                }
                "turn_context" => model = field(&p["model"]).map(String::from),
                "event_msg" if p["type"] == "token_count" => {
                    let at = timestamp(&v)?;
                    for window in ["primary", "secondary"] {
                        let q = &p["rate_limits"][window];
                        if let (Some(window_minutes), Some(used_percent), Some(resets_at)) = (
                            number(&q["window_minutes"]),
                            q["used_percent"].as_f64(),
                            number(&q["resets_at"]),
                        ) {
                            r.quotas.push(QuotaSample {
                                window_minutes,
                                used_percent,
                                resets_at,
                                sampled_at: at.into(),
                            });
                        }
                    }
                    let i = &p["info"];
                    if i.is_null() {
                        return Some(());
                    }
                    let total = number(&i["total_token_usage"]["total_tokens"])?;
                    let key = format!("{}:{total}", r.session.as_ref()?);
                    if r.calls.contains_key(&key) {
                        return Some(());
                    }
                    let u = &i["last_token_usage"];
                    let context = number(&u["input_tokens"]);
                    let cache_read = number(&u["cached_input_tokens"]);
                    let output = number(&u["output_tokens"]);
                    let input_new = match (context, cache_read) {
                        (Some(a), Some(b)) if b > a => return None,
                        (Some(a), Some(b)) => Some(a - b),
                        _ => None,
                    };
                    if input_new.is_none() || output.is_none() {
                        r.invalid()
                    }
                    r.calls.insert(
                        key,
                        Call {
                            at: at.into(),
                            model: model.clone(),
                            input_new,
                            cache_write: number(&u["cache_write_input_tokens"]),
                            cache_read,
                            output,
                            context,
                            subagent: r.parent.is_some(),
                        },
                    );
                }
                _ => {}
            }
            Some(())
        },
    );
    if !files.is_empty() {
        cache.insert(path.to_owned(), ids);
    }
    r.finish()
}

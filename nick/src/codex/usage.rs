use crate::usage::{Call, QuotaSample, Reading, field, number, timestamp};
use std::path::Path;
pub fn read(path: &Path) -> Reading {
    let mut r = Reading::default();
    let mut model = None;
    let mut first = true;
    r.scan(
        path,
        &["\"session_meta\"", "\"turn_context\"", "\"token_count\""],
        |r, v| {
            let p = &v["payload"];
            match field(&v["type"])? {
                "session_meta" if first => {
                    // A fork can contain the parent's metadata immediately after its own.
                    first = false;
                    r.session = Some(field(&p["id"])?.into());
                    r.parent = field(&p["parent_thread_id"]).map(String::from)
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
    r.finish()
}

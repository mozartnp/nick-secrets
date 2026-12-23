//! NS-105: the quota of a round (plan 3.6), pure rules over what the database gives: the use
//! measured of a run of codex, the spending of the week and of the day, the estimate of a run, the
//! limits and the flow without a reading of the quota (always in Claude, in Codex when the weekly
//! window or the estimate is missing: decision of the analyst on 2026-12-22).

use crate::agents::Engine;
use crate::db::repetition::PastRun;
use crate::usage::QuotaSample;

/// The weekly window of the quota (`window_minutes`).
pub const WEEKLY_WINDOW: i64 = 10080;
/// The most a week of repetitions may spend of the weekly quota, in percentage points (no key in
/// the `nick.conf`: the ticket says "inicialmente"; it changes when there is data).
pub const WEEKLY_LIMIT_PP: f64 = 20.0;
/// The most a day of repetitions may spend, in percentage points of the weekly quota.
pub const DAILY_LIMIT_PP: f64 = 10.0;
/// The slack of the comparisons with a limit (the sums of `f64`).
const EPSILON: f64 = 1e-9;

/// The use of the weekly quota measured in a run of codex.
#[derive(Debug, Clone, PartialEq)]
pub struct Used {
    pub before: f64,
    pub after: f64,
    pub resets_at: i64,
    /// `after - before`, never negative.
    pub used: f64,
}

/// The use of a run of codex: the last weekly sample of its rollout less `before` (the newest
/// weekly sample of `usage_quotas` read when the run started) when it is of the same window,
/// otherwise the first sample of the rollout in that window (it undercounts the first call:
/// accepted). `None` without a weekly sample in the rollout.
pub fn measured(before: Option<&QuotaSample>, rollout: &[QuotaSample]) -> Option<Used> {
    let weekly: Vec<&QuotaSample> = rollout
        .iter()
        .filter(|s| s.window_minutes == WEEKLY_WINDOW)
        .collect();
    let after = *weekly.last()?;
    let start = before
        .filter(|b| b.window_minutes == WEEKLY_WINDOW && b.resets_at == after.resets_at)
        .or_else(|| {
            weekly
                .iter()
                .copied()
                .find(|s| s.resets_at == after.resets_at)
        })?;
    Some(Used {
        before: start.used_percent,
        after: after.used_percent,
        resets_at: after.resets_at,
        used: (after.used_percent - start.used_percent).max(0.0),
    })
}

/// What the repetitions of an engine spent of the weekly window that resets at `resets_at` (the
/// current one), whatever their result: the quota was spent.
pub fn week_spent(history: &[PastRun], resets_at: i64) -> f64 {
    history
        .iter()
        .filter(|r| r.quota_resets_at == Some(resets_at))
        .filter_map(|r| r.quota_used)
        .fold(0.0, |sum, used| sum + used)
}

/// What the repetitions of an engine spent in the local day of `now`: `day` gives the local day
/// of an instant (`launcher::local_day` in production, injected in the tests).
pub fn day_spent(history: &[PastRun], now: i64, day: impl Fn(i64) -> String) -> f64 {
    let today = day(now);
    history
        .iter()
        .filter(|r| r.finished_at.is_some_and(|at| day(at) == today))
        .filter_map(|r| r.quota_used)
        .fold(0.0, |sum, used| sum + used)
}

/// What a planned run is, for its estimate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key<'a> {
    pub case_fingerprint: &'a str,
    pub kind: &'a str,
    /// `None`: the default.
    pub variant_fingerprint: Option<&'a str>,
}

/// The estimate of a run, in pp, and how many past runs it is the median of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Estimate {
    pub pp: f64,
    pub runs: usize,
}

/// The estimate of a run: the median (`quality::median`, in thousandths of pp) of the use of the
/// runs `ok` of the same case and variant; without one, of the same type; without one, `None`.
pub fn estimate(history: &[PastRun], key: &Key) -> Option<Estimate> {
    let ok = || {
        history.iter().filter(|r| {
            r.result.as_deref() == Some("ok") && r.kind == key.kind && r.judge_fingerprint.is_none()
        })
    };
    let of_case: Vec<f64> = ok()
        .filter(|r| {
            r.case_fingerprint == key.case_fingerprint
                && r.variant_fingerprint.as_deref() == key.variant_fingerprint
        })
        .filter_map(|r| r.quota_used)
        .collect();
    median(of_case).or_else(|| median(ok().filter_map(|r| r.quota_used).collect()))
}

fn median(used: Vec<f64>) -> Option<Estimate> {
    let thousandths: Vec<i64> = used.iter().map(|u| (u * 1000.0).round() as i64).collect();
    crate::quality::median(&thousandths).map(|m| Estimate {
        pp: m / 1000.0,
        runs: used.len(),
    })
}

pub fn judge_estimate(history: &[PastRun], judge: &str, case: &str) -> Option<Estimate> {
    let ok = || {
        history.iter().filter(|r| {
            r.judge_fingerprint.as_deref() == Some(judge) && r.result.as_deref() == Some("ok")
        })
    };
    median(
        ok().filter(|r| r.case_fingerprint == case)
            .filter_map(|r| r.quota_used)
            .collect(),
    )
    .or_else(|| median(ok().filter_map(|r| r.quota_used).collect()))
}

/// What the repetitions of the engine already spent.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Spent {
    pub week: f64,
    pub day: f64,
}

/// The first limit `spent` plus `estimates` passes (the weekly one first): its name, its value,
/// what was spent of it and how many of the runs, in order, fit in **both** limits at once.
fn passed(spent: Spent, estimates: &[f64]) -> Option<(&'static str, f64, f64, usize)> {
    let total: f64 = estimates.iter().sum();
    let limits = [
        ("semanal", WEEKLY_LIMIT_PP, spent.week),
        ("diário", DAILY_LIMIT_PP, spent.day),
    ];
    let fits_in = |limit: f64, used: f64| {
        let mut sum = used;
        estimates
            .iter()
            .take_while(|e| {
                sum += *e;
                sum <= limit + EPSILON
            })
            .count()
    };
    let fits = limits
        .iter()
        .map(|(_, limit, used)| fits_in(*limit, *used))
        .min()
        .unwrap_or_default();
    limits
        .into_iter()
        .find(|(_, limit, used)| used + total > limit + EPSILON)
        .map(|(name, limit, used)| (name, limit, used, fits))
}

/// `x` in pp with one decimal and a comma (`16,0`).
pub(crate) fn pp(x: f64) -> String {
    decimal_places(x, 1)
}

pub(super) fn decimal_places(x: f64, places: usize) -> String {
    format!("{x:.places$}").replace('.', ",")
}

/// A number without decimals when whole (`37`), with one otherwise (`12,5`).
pub(super) fn compact_decimal(x: f64) -> String {
    if x.fract() == 0.0 {
        format!("{x:.0}")
    } else {
        pp(x)
    }
}

/// Whether a round of `estimates` (one per planned run) fits in the limits of the week and of the
/// day, after what was `spent`; the refusal says how many runs fit.
pub fn check(spent: Spent, estimates: &[f64]) -> Result<(), String> {
    match passed(spent, estimates) {
        None => Ok(()),
        Some((name, limit, used, fits)) => Err(format!(
            "Esta rodada passaria do limite {name} do Codex ({limit:.0} pp): já usados {} pp, \
             estimativa {} pp. {}",
            pp(used),
            pp(estimates.iter().sum()),
            match fits {
                0 => "Não cabe nenhuma execução.".to_string(),
                1 => "Cabe 1 execução.".to_string(),
                n => format!("Cabem {n} execuções."),
            }
        )),
    }
}

/// Whether the run `number` of a round, of `estimate`, still fits after what was `spent` (with the
/// runs already done): otherwise the round stops before it.
pub fn next_fits(spent: Spent, estimate: f64, number: usize) -> Result<(), String> {
    match passed(spent, &[estimate]) {
        None => Ok(()),
        Some((name, limit, used, _)) => Err(format!(
            "A rodada parou antes da execução {number}: ela passaria do limite {name} do Codex \
             ({limit:.0} pp): já usados {} pp, estimativa {} pp.",
            pp(used),
            pp(estimate)
        )),
    }
}

/// Why the nick cannot hold the limits by itself, and the operator gives the most runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// Claude: its quota is read only by its status line, which `-p` does not run.
    Claude,
    /// Codex: no weekly window in `usage_quotas`.
    Window,
    /// Codex: no estimate of a planned run.
    Estimate,
    Both,
}

/// What is missing for the nick to hold the limits of `engine`: in Codex, the weekly window or the
/// estimate (either one: decision of the analyst on 2026-12-22).
pub fn missing(engine: Engine, window_known: bool, estimate_known: bool) -> Option<Missing> {
    match (engine, window_known, estimate_known) {
        (Engine::Claude, _, _) => Some(Missing::Claude),
        (Engine::Codex, true, true) => None,
        (Engine::Codex, false, true) => Some(Missing::Window),
        (Engine::Codex, true, false) => Some(Missing::Estimate),
        (Engine::Codex, false, false) => Some(Missing::Both),
    }
}

/// The question to the operator when the limits cannot be held: why, the last weekly reading of
/// `usage_quotas` (`last`: its percent and instant; the line is left out without one) at the
/// local time of `stamp` (`AAAAMMDD_HHMMSS`, `launcher::local_stamp` in production), "de hoje"
/// when its day is `today`, and the question with `planned` as the default.
pub fn operator_question(
    missing: Missing,
    last: Option<(f64, i64)>,
    today: &str,
    stamp: impl Fn(i64) -> String,
    planned: usize,
) -> String {
    let (engine, why, limits) = match missing {
        Missing::Claude => (
            "Claude",
            "A cota do Claude não pode ser lida numa execução sem interação (não há status line).",
            "20% da semana",
        ),
        Missing::Window => (
            "Codex",
            "Não há leitura da cota semanal do Codex.",
            "20 pp da semana",
        ),
        Missing::Estimate => (
            "Codex",
            "Não há estimativa de consumo deste caso (é a primeira rodada do tipo).",
            "20 pp da semana",
        ),
        Missing::Both => (
            "Codex",
            "Não há leitura da cota semanal do Codex nem estimativa de consumo deste caso.",
            "20 pp da semana",
        ),
    };
    let mut text =
        format!("{why}\nO nick não consegue garantir os limites de {limits} e 10 pp do dia.\n");
    if let Some((used, at)) = last {
        let s = stamp(at);
        let day = if s.get(..8) == Some(today) {
            "hoje".to_string()
        } else {
            format!("{}/{}", &s[6..8], &s[4..6])
        };
        text.push_str(&format!(
            "Última leitura da cota semanal do {engine}: {}% às {}:{} de {day} (de uma sessão \
             aberta pelo nick).\n",
            compact_decimal(used),
            &s[9..11],
            &s[11..13]
        ));
    }
    text.push_str(&format!(
        "Quantas execuções, no máximo, nesta rodada? (0 cancela) [{planned}] "
    ));
    text
}

/// The answer of the operator: an integer from 0 to `planned` (empty: `planned`); `None` asks
/// again.
pub fn operator_limit(answer: &str, planned: usize) -> Option<usize> {
    let answer = answer.trim();
    if answer.is_empty() {
        return Some(planned);
    }
    answer.parse::<usize>().ok().filter(|n| *n <= planned)
}

#[cfg(test)]
mod tests {
    #[test]
    fn judgments_share_spending_but_have_separate_estimates() {
        let mut h = vec![past("c", "po", None, "ok", Some(1.))];
        for (case, fp, cost) in [("c", "j", 2.), ("z", "j", 4.), ("c", "q", 9.)] {
            let mut r = past(case, "po", None, "ok", Some(cost));
            r.judge_fingerprint = Some(fp.to_owned());
            h.push(r);
        }
        assert_eq!(week_spent(&h, 7), 16.);
        assert_eq!(day_spent(&h, 100, |_| String::new()), 16.);
        assert_eq!(judge_estimate(&h, "j", "c").unwrap().pp, 2.);
        assert_eq!(judge_estimate(&h, "j", "x").unwrap().pp, 3.);
        assert!(judge_estimate(&h, "missing", "x").is_none());
        assert_eq!(
            estimate(
                &h,
                &Key {
                    case_fingerprint: "c",
                    kind: "po",
                    variant_fingerprint: None
                }
            )
            .unwrap()
            .pp,
            1.
        );
    }
    use super::*;

    fn sample(window: i64, used: f64, resets: i64) -> QuotaSample {
        QuotaSample {
            window_minutes: window,
            used_percent: used,
            resets_at: resets,
            sampled_at: "2026-12-23T10:00:00Z".into(),
        }
    }

    fn past(
        case: &str,
        kind: &str,
        variant: Option<&str>,
        result: &str,
        used: Option<f64>,
    ) -> PastRun {
        PastRun {
            judge_fingerprint: None,
            case_fingerprint: case.into(),
            kind: kind.into(),
            variant_fingerprint: variant.map(String::from),
            result: Some(result.into()),
            quota_used: used,
            quota_resets_at: Some(7),
            finished_at: Some(100),
        }
    }

    /// The day of an instant in UTC, as the local day of the tests.
    fn utc_day(secs: i64) -> String {
        (secs.div_euclid(86_400)).to_string()
    }

    #[test]
    fn the_use_measured_is_the_last_sample_less_the_one_before_the_run() {
        let rollout = [
            sample(300, 50.0, 1),
            sample(WEEKLY_WINDOW, 12.0, 7),
            sample(WEEKLY_WINDOW, 14.5, 7),
        ];
        let before = sample(WEEKLY_WINDOW, 11.0, 7);
        assert_eq!(
            measured(Some(&before), &rollout),
            Some(Used {
                before: 11.0,
                after: 14.5,
                resets_at: 7,
                used: 3.5
            })
        );
        // No sample before in the same window: the first of the rollout (it undercounts).
        let old = sample(WEEKLY_WINDOW, 90.0, 3);
        assert_eq!(
            measured(Some(&old), &rollout),
            Some(Used {
                before: 12.0,
                after: 14.5,
                resets_at: 7,
                used: 2.5
            })
        );
        assert_eq!(measured(None, &rollout).map(|u| u.used), Some(2.5));
        // The window changed in the middle: the first sample of the new one.
        let changed = [
            sample(WEEKLY_WINDOW, 98.0, 3),
            sample(WEEKLY_WINDOW, 1.0, 7),
            sample(WEEKLY_WINDOW, 2.0, 7),
        ];
        assert_eq!(
            measured(Some(&old), &changed),
            Some(Used {
                before: 1.0,
                after: 2.0,
                resets_at: 7,
                used: 1.0
            })
        );
        // A negative difference is 0; no weekly sample, nothing measured.
        let down = sample(WEEKLY_WINDOW, 20.0, 7);
        assert_eq!(measured(Some(&down), &rollout).map(|u| u.used), Some(0.0));
        assert_eq!(measured(Some(&before), &[sample(300, 1.0, 1)]), None);
    }

    #[test]
    fn the_spending_of_the_week_is_of_its_window_and_the_one_of_the_day_of_today() {
        let mut runs = vec![
            past("c", "po", None, "ok", Some(1.5)),
            past("c", "po", None, "failed", Some(2.0)),
            past("c", "po", None, "ok", None),
        ];
        let mut other = past("c", "po", None, "ok", Some(4.0));
        other.quota_resets_at = Some(3);
        other.finished_at = Some(86_400 * 2 + 5);
        runs.push(other);
        assert_eq!(
            week_spent(&runs, 7),
            3.5,
            "every result counts: the quota was spent"
        );
        assert_eq!(week_spent(&runs, 3), 4.0);
        assert_eq!(day_spent(&runs, 50, utc_day), 3.5);
        assert_eq!(
            day_spent(&runs, 86_400 * 2 + 10, utc_day),
            4.0,
            "the day turned"
        );
        assert_eq!(day_spent(&runs, 86_400 * 5, utc_day), 0.0);
    }

    #[test]
    fn the_estimate_is_of_the_case_then_of_the_type_then_none() {
        let runs = [
            past("c", "po", None, "ok", Some(1.0)),
            past("c", "po", None, "ok", Some(3.0)),
            past("c", "po", None, "failed", Some(50.0)),
            past("c", "po", Some("v"), "ok", Some(8.0)),
            past("d", "po", None, "ok", Some(5.0)),
            past("d", "review", None, "ok", Some(9.0)),
        ];
        let key = |case, kind, variant| Key {
            case_fingerprint: case,
            kind,
            variant_fingerprint: variant,
        };
        let pp = |k: &Key| estimate(&runs, k).map(|e| (e.pp, e.runs));
        assert_eq!(
            pp(&key("c", "po", None)),
            Some((2.0, 2)),
            "the median, only ok"
        );
        assert_eq!(pp(&key("c", "po", Some("v"))), Some((8.0, 1)));
        assert_eq!(
            pp(&key("c", "po", Some("w"))),
            Some((4.0, 4)),
            "of the type"
        );
        assert_eq!(pp(&key("e", "review", None)), Some((9.0, 1)));
        assert_eq!(pp(&key("e", "tech_leader", None)), None);
        assert_eq!(
            estimate(
                &[past("c", "po", None, "ok", Some(1.2344))],
                &key("c", "po", None)
            ),
            Some(Estimate { pp: 1.234, runs: 1 })
        );
    }

    #[test]
    fn a_round_past_a_limit_is_refused_with_what_fits() {
        assert_eq!(
            check(
                Spent {
                    week: 16.0,
                    day: 0.0
                },
                &[1.1; 6]
            ),
            Err(
                "Esta rodada passaria do limite semanal do Codex (20 pp): já usados 16,0 pp, \
             estimativa 6,6 pp. Cabem 3 execuções."
                    .to_string()
            )
        );
        assert_eq!(
            check(
                Spent {
                    week: 0.0,
                    day: 9.5
                },
                &[1.0, 1.0]
            ),
            Err(
                "Esta rodada passaria do limite diário do Codex (10 pp): já usados 9,5 pp, \
             estimativa 2,0 pp. Não cabe nenhuma execução."
                    .to_string()
            )
        );
        assert_eq!(
            check(
                Spent {
                    week: 18.0,
                    day: 0.0
                },
                &[1.5, 1.5]
            )
            .unwrap_err(),
            "Esta rodada passaria do limite semanal do Codex (20 pp): já usados 18,0 pp, \
             estimativa 3,0 pp. Cabe 1 execução."
        );
        assert_eq!(
            check(
                Spent {
                    week: 14.0,
                    day: 4.0
                },
                &[3.0, 3.0]
            ),
            Ok(()),
            "exactly at the limit"
        );
        assert_eq!(check(Spent::default(), &[]), Ok(()));
    }

    #[test]
    fn what_fits_holds_both_limits_at_once() {
        // The week passes first (16 + 5 > 20, 4 fit in it), but the day lets only 1 in (9 + 1).
        assert_eq!(
            check(
                Spent {
                    week: 16.0,
                    day: 9.0
                },
                &[1.0; 5]
            ),
            Err(
                "Esta rodada passaria do limite semanal do Codex (20 pp): já usados 16,0 pp, \
                 estimativa 5,0 pp. Cabe 1 execução."
                    .to_string()
            )
        );
    }

    #[test]
    fn the_round_stops_when_the_next_run_would_pass_a_limit() {
        assert_eq!(
            next_fits(
                Spent {
                    week: 17.0,
                    day: 0.0
                },
                2.0,
                4
            ),
            Ok(())
        );
        assert_eq!(
            next_fits(
                Spent {
                    week: 17.0,
                    day: 9.0
                },
                2.0,
                4
            ),
            Err(
                "A rodada parou antes da execução 4: ela passaria do limite diário do Codex \
                 (10 pp): já usados 9,0 pp, estimativa 2,0 pp."
                    .to_string()
            )
        );
    }

    #[test]
    fn without_a_reading_the_operator_gives_the_limit() {
        use crate::agents::Engine;
        assert_eq!(missing(Engine::Claude, true, true), Some(Missing::Claude));
        assert_eq!(missing(Engine::Codex, true, true), None);
        assert_eq!(missing(Engine::Codex, false, true), Some(Missing::Window));
        assert_eq!(missing(Engine::Codex, true, false), Some(Missing::Estimate));
        assert_eq!(missing(Engine::Codex, false, false), Some(Missing::Both));
        let stamp = |secs: i64| {
            if secs < 1000 {
                "20261223_140205".to_string()
            } else {
                "20261220_090000".to_string()
            }
        };
        assert_eq!(
            operator_question(Missing::Claude, Some((37.0, 10)), "20261223", stamp, 6),
            "A cota do Claude não pode ser lida numa execução sem interação (não há status line).\n\
             O nick não consegue garantir os limites de 20% da semana e 10 pp do dia.\n\
             Última leitura da cota semanal do Claude: 37% às 14:02 de hoje (de uma sessão aberta pelo nick).\n\
             Quantas execuções, no máximo, nesta rodada? (0 cancela) [6] "
        );
        assert_eq!(
            operator_question(Missing::Both, Some((12.5, 5000)), "20261223", stamp, 4),
            "Não há leitura da cota semanal do Codex nem estimativa de consumo deste caso.\n\
             O nick não consegue garantir os limites de 20 pp da semana e 10 pp do dia.\n\
             Última leitura da cota semanal do Codex: 12,5% às 09:00 de 20/12 (de uma sessão aberta pelo nick).\n\
             Quantas execuções, no máximo, nesta rodada? (0 cancela) [4] "
        );
        assert!(
            operator_question(Missing::Window, None, "20261223", stamp, 2)
                .starts_with("Não há leitura da cota semanal do Codex.\nO nick")
        );
        assert!(operator_question(Missing::Estimate, None, "20261223", stamp, 2).starts_with(
            "Não há estimativa de consumo deste caso (é a primeira rodada do tipo).\nO nick não \
             consegue garantir os limites de 20 pp da semana e 10 pp do dia.\nQuantas"
        ));
        assert_eq!(operator_limit("", 6), Some(6));
        assert_eq!(operator_limit(" 3\n", 6), Some(3));
        assert_eq!(operator_limit("0", 6), Some(0));
        for bad in ["7", "-1", "x", "2.5"] {
            assert_eq!(operator_limit(bad, 6), None, "{bad}");
        }
    }
}

//! Local quality metrics. Unknown measurements never enter a reference sample.
use crate::{config, usage::Totals};
use std::collections::BTreeMap;

#[derive(Default, Debug, Clone)]
pub struct Round {
    pub origins: Option<[i64; 2]>,
    pub at: String,
    pub approved: Option<bool>,
    pub severity: Option<[i64; 3]>,
    pub estimated: bool,
}
#[derive(Default, Debug, Clone)]
pub struct Activity {
    pub interventions: Option<usize>,
    pub partial: bool,
    pub sessions: usize,
    pub first: String,
    pub last: String,
}
#[derive(Default, Debug, Clone)]
pub struct Quality {
    pub rounds: Vec<Round>,
    pub stages: BTreeMap<String, Activity>,
    pub alerts: Vec<Alert>,
}
#[derive(Debug, Clone)]
pub enum AlertKind {
    Tokens(String),
    Rework,
}
#[derive(Debug, Clone)]
pub struct Alert {
    pub active: bool,
    pub reason: String,
    pub factor: f64,
    pub kind: AlertKind,
}
#[derive(Default, Debug, Clone, Copy)]
pub struct Origins {
    pub escaped: i64,
    pub introduced: i64,
    pub unmarked: i64,
}
impl Origins {
    pub fn add(&mut self, other: Self) {
        self.escaped = self.escaped.saturating_add(other.escaped);
        self.introduced = self.introduced.saturating_add(other.introduced);
        self.unmarked = self.unmarked.saturating_add(other.unmarked);
    }
}
/// Chronology spans all engines of a ticket.
pub fn ordered_rounds<'a>(rounds: impl Iterator<Item = &'a Round>) -> Vec<&'a Round> {
    let mut rows: Vec<_> = rounds.collect();
    rows.sort_by_cached_key(|r| crate::snapshot::instant(&r.at));
    rows
}
pub fn later_problems(rows: &[&Round]) -> (Option<i64>, Origins) {
    let mut total = Some(0i64);
    let mut counts = Origins::default();
    for r in rows.iter().skip(1) {
        let [escaped, introduced] = r.origins.unwrap_or_default();
        let problems = r
            .severity
            .map(|s| s.into_iter().fold(0i64, i64::saturating_add));
        total = total.zip(problems).map(|(a, b)| a.saturating_add(b));
        counts.add(Origins {
            escaped,
            introduced,
            unmarked: problems
                .unwrap_or_default()
                .saturating_sub(escaped)
                .saturating_sub(introduced)
                .max(0),
        });
    }
    (total, counts)
}
impl Quality {
    pub fn approved_at(&self) -> Option<usize> {
        self.rounds
            .iter()
            .position(|r| r.approved == Some(true))
            .map(|i| i + 1)
    }
    pub fn severity(&self) -> Option<([i64; 3], bool)> {
        let mut sum = [0i64; 3];
        let mut known = 0;
        for values in self.rounds.iter().filter_map(|r| r.severity) {
            known += 1;
            for (s, v) in sum.iter_mut().zip(values) {
                *s = s.saturating_add(v);
            }
        }
        (known > 0).then_some((sum, known != self.rounds.len()))
    }
    pub(crate) fn count(&self) -> Option<i64> {
        (!self.rounds.is_empty() && !self.stages.get("review").is_some_and(|a| a.partial))
            .then_some(self.rounds.len() as i64)
    }
}
pub(crate) fn tokens(t: &Totals) -> Option<i64> {
    if t.partial {
        return None;
    }
    t.input?.checked_add(t.cache?)?.checked_add(t.output?)
}
pub(crate) fn median(sample: &[i64]) -> Option<f64> {
    if sample.is_empty() {
        return None;
    }
    let mut values = sample.to_vec();
    values.sort_unstable();
    let n = values.len();
    Some((values[n / 2] as f64 + values[(n - 1) / 2] as f64) / 2.)
}
pub(crate) struct Limits {
    pub factor: f64,
    pub minimum: usize,
    pub invalid: bool,
}
impl Limits {
    pub fn load(project: &std::path::Path) -> Self {
        let bytes = std::fs::read(project.join(config::CWD_FILE_NAME)).unwrap_or_default();
        Self::parse(&bytes)
    }
    pub fn parse(bytes: &[u8]) -> Self {
        let loaded = config::load(config::CWD_FILE_NAME.as_bytes(), bytes);
        let value = |key: &str| {
            loaded
                .values
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| String::from_utf8_lossy(v).into_owned())
                .unwrap_or_default()
        };
        let f = value("ALERT_FACTOR").replace(',', ".");
        let n = value("ALERT_MIN_TICKETS");
        let factor = f.parse::<f64>().ok().filter(|v| {
            v.is_finite() && *v > 1. && f.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        });
        let minimum = n.parse::<usize>().ok().filter(|v| *v >= 3);
        Self {
            factor: factor.unwrap_or(2.),
            minimum: minimum.unwrap_or(8),
            invalid: (!f.is_empty() && factor.is_none()) || (!n.is_empty() && minimum.is_none()),
        }
    }
    pub fn compare(&self, amount: Option<i64>, sample: &[i64], rounds: bool) -> (bool, String) {
        let n = sample.len();
        let limit = format!(
            "{}× a mediana de {n} tickets (mínimo {})",
            self.factor, self.minimum
        );
        let Some(value) = amount else {
            return (false, format!("sem dados ou parcial · {limit}"));
        };
        if n < self.minimum {
            return (
                false,
                format!(
                    "histórico pequeno: {n} de {} tickets · {limit}",
                    self.minimum
                ),
            );
        }
        let middle = median(sample).unwrap_or_default();
        if middle == 0. {
            return (false, format!("mediana zero · {limit}"));
        }
        let active = (!rounds || value >= 2) && value as f64 > middle * self.factor;
        (
            active,
            format!(
                "{value} {} {limit} · mediana {middle}",
                if active {
                    "acima de"
                } else {
                    "dentro do limite de"
                }
            ),
        )
    }
}

#[derive(Default, Debug, Clone)]
pub struct Baseline {
    pub sessions: usize,
    pub done: usize,
    pub first: String,
    pub last: String,
    pub tokens: Vec<i64>,
    pub rounds: Vec<i64>,
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn later_problems_follow_instants_across_engines() {
        let first = Round {
            at: "2026-01-01T00:00:00Z".into(),
            severity: Some([9, 0, 0]),
            origins: Some([0, 0]),
            ..Default::default()
        };
        let next = Round {
            at: "2026-01-01T00:00:00.001Z".into(),
            severity: Some([0, 1, 0]),
            origins: Some([2, 0]),
            ..Default::default()
        };
        let rounds = ordered_rounds([&next, &first].into_iter());
        let (later, counts) = later_problems(&rounds);
        assert_eq!((later, counts.escaped, counts.unmarked), (Some(1), 2, 0));
    }
    #[test]
    fn limits_and_medians() {
        let limits = Limits::parse(b"");
        assert_eq!(
            (limits.factor, limits.minimum, limits.invalid),
            (2., 8, false)
        );
        let check = |n, amount| limits.compare(amount, &vec![10; n], false);
        assert!(!check(7, Some(21)).0);
        assert!(!check(8, Some(20)).0);
        assert!(check(8, Some(21)).0);
        assert!(!check(8, None).0);
        assert!(!limits.compare(Some(20), &[0; 8], false).0);
        assert_eq!(median(&[2, 9, 1, 3]), Some(2.5));
        let limits = Limits::parse(b"ALERT_FACTOR=\"1,5\"\nALERT_MIN_TICKETS=\"3\"");
        assert!(limits.compare(Some(2), &[1; 3], true).0);
        let limits = Limits::parse(b"ALERT_FACTOR=\"1\"\nALERT_MIN_TICKETS=\"2\"");
        assert_eq!(
            (limits.factor, limits.minimum, limits.invalid),
            (2., 8, true)
        );
    }
    /// The notes of the two keys (the missing-key warning and the empty field of the form) say
    /// the defaults these limits use.
    #[test]
    fn the_notes_say_the_defaults() {
        let limits = Limits::parse(b"");
        let note = |name: &str| {
            config::NICK_KEYS
                .iter()
                .find(|k| k.name == name)
                .unwrap()
                .note
        };
        assert!(
            note("ALERT_FACTOR").starts_with(&format!("vazio usa o padrão {}:", limits.factor)),
            "{}",
            note("ALERT_FACTOR")
        );
        assert!(
            note("ALERT_MIN_TICKETS")
                .starts_with(&format!("vazio usa o padrão {}:", limits.minimum)),
            "{}",
            note("ALERT_MIN_TICKETS")
        );
    }
    #[test]
    fn mixed_reviews() {
        let mut q = Quality::default();
        assert_eq!(q.severity(), None);
        q.rounds.push(Round {
            at: "1".into(),
            approved: Some(true),
            severity: Some([1, 0, 0]),
            estimated: false,
            origins: None,
        });
        assert_eq!(q.approved_at(), Some(1));
        q.rounds.push(Round {
            at: "2".into(),
            approved: Some(false),
            severity: Some([0, 1, 2]),
            estimated: false,
            origins: None,
        });
        q.rounds.push(Round {
            at: "3".into(),
            ..Default::default()
        });
        assert_eq!(q.severity(), Some(([1, 1, 2], true)));
    }
}

//! Comparisons include only completed blind assessments of the same case, engine and judge.
use super::{
    case,
    judge::Mark,
    quota::decimal_places,
    round::{Clock, Terminal, decimal, iso_utc, project_key, tokens_text},
};
use crate::{
    db::{
        Db,
        repetition::{Decision, EvaluationRound},
    },
    quality::median,
    variants::{self, Interval, Verdict},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub const REPETITION_MIN_RUNS: usize = 6;
#[derive(Default)]
struct Stats {
    n: usize,
    quality: Vec<i64>,
    // Known, missed, false alarms, real unlisted and unmatched.
    review: [usize; 5],
}

fn review(marks: &[Mark], defects: usize) -> [usize; 5] {
    let known = marks
        .iter()
        .filter_map(|m| m.defect)
        .collect::<BTreeSet<_>>()
        .len();
    let count = |v: &str| marks.iter().filter(|m| m.value == v).count();
    [
        known,
        defects.saturating_sub(known),
        count("false_alarm"),
        count("real_unlisted"),
        count("unmatched"),
    ]
}

impl Stats {
    fn add(&mut self, marks: &[Mark], defects: usize) {
        if marks.is_empty() {
            return;
        }
        self.n += 1;
        let n = marks.iter().filter(|m| m.item == "criterion").count();
        let met = marks.iter().filter(|m| m.value == "met").count();
        if let Some(value) = (met * 1000 + n / 2).checked_div(n) {
            self.quality.push(value as i64);
        }
        for (total, value) in self.review.iter_mut().zip(review(marks, defects)) {
            *total += value;
        }
    }
    fn text(&self, is_review: bool, judge: bool) -> String {
        let mut text = median(&self.quality)
            .map_or_else(|| "sem dados".into(), |m| format!("{:.0}%", m / 10.));
        if is_review && self.n > 0 {
            let [known, missed, alarms, real, other] =
                self.review.map(|v| v as f64 / self.n as f64);
            text.push_str(&format!(
                " · achados {} de {:.0} · omissões {}",
                decimal(known),
                known + missed,
                decimal(missed)
            ));
            if judge {
                text.push_str(&format!(" · não conferem {}", decimal(other)));
            } else {
                text.push_str(&format!(
                    " · alarmes falsos {} · reais não listados {}",
                    decimal(alarms),
                    decimal(real)
                ));
            }
        }
        text
    }
}
fn verdict(
    v: &Stats,
    b: &Stats,
    cost: Option<Interval>,
    quality: Option<Interval>,
) -> (Verdict, &'static str) {
    use Verdict::*;
    if v.n.min(b.n) < REPETITION_MIN_RUNS {
        return (More, "Amostra pequena.");
    }
    if quality.is_some_and(|q| q.point < 0.) {
        return (Reject, "Menos critérios atendidos.");
    }
    if v.review[1] * b.n > b.review[1] * v.n {
        return (Reject, "Mais omissões.");
    }
    if v.review[2] * b.n > b.review[2] * v.n {
        return (Reject, "Mais alarmes falsos.");
    }
    if cost.is_some_and(|c| c.low >= 1.) {
        return (Reject, "O intervalo não indica redução do consumo.");
    }
    if cost.is_some_and(|c| c.high < 1.) && quality.is_some() {
        return (Adopt, "Menor consumo sem piora da qualidade.");
    }
    (More, "Dados insuficientes ou intervalo inconclusivo.")
}
fn agree(a: &Mark, j: &Mark) -> bool {
    (a.value == j.value && a.defect == j.defect)
        || (j.value == "unmatched" && matches!(a.value, "false_alarm" | "real_unlisted"))
}
fn describe(m: &Mark) -> String {
    match m.value {
        "met" => "atende".into(),
        "unmet" => "não atende".into(),
        "known" => format!("defeito {}", m.defect.unwrap_or_default()),
        "false_alarm" => "alarme falso".into(),
        "real_unlisted" => "real, não listado".into(),
        _ => "não confere".into(),
    }
}
fn agreement(same: usize, n: usize) -> String {
    if n == 0 {
        "sem dados".into()
    } else {
        format!("{:.0}% de {n} itens", 100. * same as f64 / n as f64)
    }
}

#[derive(Default)]
struct Participant {
    name: String,
    analyst: Stats,
    judge: Stats,
    tokens: Vec<i64>,
    pp: Vec<i64>,
    same: usize,
    items: usize,
}
impl Participant {
    fn scores(&self, automatic: bool) -> &Stats {
        if automatic {
            &self.judge
        } else {
            &self.analyst
        }
    }
}

fn interval_text(x: Option<Interval>, scale: f64, unit: &str) -> String {
    x.map_or_else(
        || "sem dados".into(),
        |i| {
            format!(
                "{}{unit} (90%: {}–{})",
                decimal_places(i.point * scale, 2),
                decimal_places(i.low * scale, 2),
                decimal_places(i.high * scale, 2)
            )
        },
    )
}
pub(super) fn decision_name(key: &str) -> &'static str {
    match key {
        "adopt" => "adotar",
        "reject" => "rejeitar",
        _ => "testar mais",
    }
}

fn report(
    db: &Db,
    rounds: &[EvaluationRound],
    name: &str,
    term: &mut dyn Terminal,
    clock: &dyn Clock,
    interactive: bool,
    automatic: bool,
) -> rusqlite::Result<()> {
    let first = &rounds[0];
    let judge = first.judge_fp.as_ref().map_or_else(
        || "sem juiz".into(),
        |fp| {
            format!(
                "juiz {} ({})",
                first.judge_name.as_deref().unwrap_or_default(),
                fp.chars().take(7).collect::<String>()
            )
        },
    );
    term.print(&format!(
        "Resultado · {name} · {} · {} · {judge} · caso {}\n",
        case::TYPES
            .into_iter()
            .find(|t| t.key() == first.kind)
            .map_or(first.kind.as_str(), |t| t.stage().label()),
        variants::engine_named(&first.engine).map_or(first.engine.as_str(), |e| e.label()),
        first.fingerprint.chars().take(7).collect::<String>()
    ));
    let mut participants = BTreeMap::<Option<i64>, Participant>::new();
    let mut differences = vec![];
    let mut same = 0;
    let mut items = 0;
    let mut failed = 0;
    let mut total = 0;
    for round in rounds {
        let defects = round.defects.as_ref().map_or(0, Vec::len);
        for run in &round.runs {
            let p = participants.entry(run.variant).or_default();
            p.name = run.name.clone().unwrap_or_else(|| "padrão".into());

            p.judge.add(&run.judge, defects);
            p.tokens.extend(run.tokens);
            p.pp.extend(run.pp.map(|v| (v * 1000.).round() as i64));
            if automatic {
                continue;
            }
            p.analyst.add(&run.analyst, defects);
            total += 1;
            if run.judge.is_empty() {
                failed += 1;
                continue;
            }
            for a in &run.analyst {
                if let Some(j) = run
                    .judge
                    .iter()
                    .find(|m| m.item == a.item && m.number == a.number)
                {
                    items += 1;
                    p.items += 1;
                    if agree(a, j) {
                        same += 1;
                        p.same += 1;
                    } else {
                        let item = if a.item == "criterion" {
                            "critério"
                        } else {
                            "achado"
                        };
                        differences.push((
                            run.id,
                            format!(
                                "{} {item} {} (juiz: {} / analista: {})",
                                run.label,
                                a.number,
                                describe(j),
                                describe(a)
                            ),
                        ));
                    }
                }
            }
        }
    }
    let empty = Participant::default();
    let base = participants.get(&None).unwrap_or(&empty);
    let baseline = base.scores(automatic);
    let is_review = first.kind == "review";
    let mut decisions = vec![];
    for (&id, p) in &participants {
        let scores = p.scores(automatic);
        let n = scores.n;
        let tokens = median(&p.tokens).map_or_else(|| "sem dados".into(), tokens_text);
        let mut line = format!("  {} · {n} saídas · {tokens}", p.name);
        if first.engine == "codex" {
            line.push_str(&median(&p.pp).map_or_else(
                || " · cota sem dados".into(),
                |x| format!(" · {} pp", decimal_places(x / 1000., 3)),
            ));
        }
        line.push_str(&format!(
            " · critérios {}",
            scores.text(is_review, automatic)
        ));
        if !automatic && first.judge_fp.is_some() {
            line.push_str(&format!(
                " (juiz: {}) · concordância {}",
                p.judge.text(is_review, true),
                agreement(p.same, p.items)
            ));
        }
        term.print(&format!("{line}\n"));
        let Some(variant) = id else { continue };
        let cost = variants::interval(&p.tokens, &base.tokens);
        let quality = variants::bootstrap(&scores.quality, &baseline.quality, |a, b| a - b);
        term.print(&format!(
            "    consumo {} · critérios {}\n",
            interval_text(cost, 1., "×"),
            interval_text(quality, 0.1, " pp")
        ));
        if n.min(baseline.n) < REPETITION_MIN_RUNS {
            term.print(&format!(
                "    Amostra pequena: {} de {REPETITION_MIN_RUNS} saídas no padrão, \
                 {n} de {REPETITION_MIN_RUNS} na variante.\n",
                baseline.n
            ));
        }
        let (suggestion, reason) = verdict(scores, baseline, cost, quality);
        let key = match suggestion {
            Verdict::Adopt => "adopt",
            Verdict::Reject => "reject",
            Verdict::More => "more",
        };
        term.print(&format!("    Sugestão: {}. {reason}\n", decision_name(key)));
        decisions.push((variant, p, key, reason));
    }
    if participants.values().any(|p| p.analyst.review[3] > 0) {
        term.print("Considere acrescentá-los ao defeitos.md (isso cria outra versão do caso).\n");
    }
    if !automatic && first.judge_fp.is_some() {
        if failed > 0 {
            term.print(&format!("juiz falhou em {failed} de {total} saídas\n"));
        }
        term.print(&format!(
            "Concordância juiz × analista: {}\n",
            agreement(same, items)
        ));
        if items > 0 && same * 5 < items * 4 {
            term.print("juiz pouco calibrado: confira as divergências\n");
        }
        differences.sort_by_key(|d| std::cmp::Reverse(d.0));
        if !differences.is_empty() {
            term.print(&format!(
                "Divergências: {}\n",
                differences
                    .into_iter()
                    .take(10)
                    .map(|d| d.1)
                    .collect::<Vec<_>>()
                    .join(" · ")
            ));
        }
    }
    if interactive {
        for (variant, p, suggestion, reason) in decisions {
            let question = format!(
                "Decisão para {} (a = adotar, r = rejeitar, t = testar mais, Enter = depois): ",
                p.name
            );
            let decision = loop {
                match term.ask(&question).unwrap_or_default().trim() {
                    "a" | "A" => break "adopt",
                    "r" | "R" => break "reject",
                    "t" | "T" => break "more",
                    "" => break "",
                    _ => term.print("Opção inválida.\n"),
                }
            };
            if decision.is_empty() {
                continue;
            }
            let note = term.ask("Observação (opcional): ").unwrap_or_default();
            let reason = if automatic {
                format!("Avaliação exclusivamente automática. {reason}")
            } else {
                reason.to_string()
            };
            db.repetition_decide(
                first.id,
                &Decision {
                    variant,
                    decision,
                    suggestion,
                    reason: &reason,
                    note: &note,
                    runs: p.scores(automatic).n,
                    defaults: baseline.n,
                    at: &iso_utc(clock.now()),
                },
            )?;
        }
    }
    Ok(())
}

fn complete_judge(round: &EvaluationRound) -> bool {
    round.judge_fp.is_some()
        && round.criteria.as_ref().is_some_and(|criteria| {
            !criteria.is_empty()
                && round.runs.iter().all(|run| {
                    run.judge
                        .iter()
                        .filter(|mark| mark.item == "criterion")
                        .map(|mark| mark.number)
                        .eq(1..=criteria.len())
                })
        })
}

pub fn show(
    db: &Db,
    project: &Path,
    name: &str,
    term: &mut dyn Terminal,
    clock: &dyn Clock,
    interactive: bool,
) -> i32 {
    let key = project_key(project);
    let result = (|| -> rusqlite::Result<()> {
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        let mut pending = 0;
        for r in db.repetition_results(&key, name)? {
            if r.status == "running" {
                pending += 1;
                continue;
            }
            // Never mix partial human scores with judge scores within a comparison.
            let automatic = r.runs.iter().any(|run| run.analyst.is_empty());
            if automatic && !complete_judge(&r) {
                pending += 1;
                continue;
            }
            groups
                .entry((
                    automatic,
                    r.fingerprint.clone(),
                    r.engine.clone(),
                    r.judge_fp.clone(),
                ))
                .or_default()
                .push(r);
        }
        if pending > 0 {
            let action = if pending == 1 {
                "1 rodada aguarda".to_string()
            } else {
                format!("{pending} rodadas aguardam")
            };
            term.print(&format!("{action} conclusão ou avaliação. Após a conclusão, rode \"nick repeticao <projeto> {name} avaliar\".\n"));
        }
        if groups.is_empty() {
            term.print("Resultado sem dados.\n");
        }
        for ((automatic, ..), group) in groups {
            if automatic {
                term.print("Avaliação exclusivamente automática. Concordância juiz × analista: indisponível.\n");
            }
            report(db, &group, name, term, clock, interactive, automatic)?;
        }
        Ok(())
    })();
    if let Err(e) = result {
        term.fail(&format!("Erro no resultado: {e}.\n"));
        1
    } else {
        0
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn suggestions_and_uncertainty() {
        let b = Stats {
            n: 6,
            quality: vec![800; 6],
            ..Default::default()
        };
        let mut v = Stats {
            n: 5,
            quality: vec![800; 6],
            ..Default::default()
        };
        let good = variants::interval(&[70; 6], &[100; 6]);
        let bad = variants::interval(&[100; 6], &[100; 6]);
        let equal = variants::bootstrap(&[800; 6], &[800; 6], |a, b| a - b);
        assert_eq!(verdict(&v, &b, good, equal).0, Verdict::More);
        v.n = 6;
        assert_eq!(verdict(&v, &b, good, equal).0, Verdict::Adopt);
        assert_eq!(verdict(&v, &b, bad, equal).0, Verdict::Reject);
        assert_eq!(verdict(&v, &b, None, equal).0, Verdict::More);
        assert_eq!(verdict(&v, &b, good, None).0, Verdict::More);
        let lower = variants::bootstrap(&[700; 6], &[800; 6], |a, b| a - b);
        assert_eq!(lower.unwrap().low, -100.);
        assert_eq!(verdict(&v, &b, good, lower).0, Verdict::Reject);
        v.review[1] = 1;
        assert_eq!(verdict(&v, &b, good, equal).0, Verdict::Reject);
        v.review = [0, 0, 1, 0, 0];
        assert_eq!(verdict(&v, &b, good, equal).0, Verdict::Reject);
    }
    #[test]
    fn review_counts_distinct_defects_and_agreement() {
        let make = |value, defect| Mark {
            item: "finding",
            number: 1,
            value,
            defect,
            reason: None,
        };
        let known = make("known", Some(2));
        let unmatched = make("unmatched", None);
        let real = make("real_unlisted", None);
        let false_alarm = make("false_alarm", None);
        assert!(agree(&real, &unmatched) && agree(&false_alarm, &unmatched));
        assert!(!agree(&known, &unmatched));
        assert_eq!(
            review(&[known.clone(), known, real, false_alarm], 3),
            [1, 2, 1, 1, 0]
        );
    }
}

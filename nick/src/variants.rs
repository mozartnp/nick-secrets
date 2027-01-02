//! NS-91: the variants of a project (`.nick/variants/<nome>/`), the choice of the draw on the
//! opening of an agent and the comparison of each variant with the default it was drawn against.
//! Only `load_all` reads the disk; the rest is pure.

use crate::{
    agents::{Engine, Stage},
    config::{Key, scan_keys},
    stages::StageType,
    tickets::jira_id_valid,
};
use std::{collections::BTreeMap, fs, path::Path};

/// The model and the effort a variant gives to the engine (empty: inherit the stage setting),
/// on the launch and on every resume (`claude::args`, `codex::args`, `codex::resume_args`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Applied {
    pub model: String,
    pub effort: String,
}

/// A key of `variant.conf`, read by `config::scan_keys` like the ones of `nick.conf`.
pub(crate) const fn key(name: &'static str) -> Key {
    Key {
        name,
        default: "",
        note: "",
        comment: "",
        label: name,
    }
}
/// The keys of `variant.conf`, all required.
const VARIANT_KEYS: &[Key] = &[
    key("ENGINE"),
    key("STAGES"),
    key("MODEL"),
    key("EFFORT"),
    key("ALTERNATE"),
];
/// The templates of a variant by type (`<tipo>.md`), replacing the embedded ones.
type Templates = BTreeMap<StageType, Vec<u8>>;
/// A valid variant: its folder `name`, the engine and the stages it applies to, the model and
/// the effort (empty: inherit the stage setting), its templates and whether it enters the draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variant {
    pub name: String,
    pub engine: Engine,
    pub stages: Vec<Stage>,
    pub model: String,
    pub effort: String,
    pub templates: Templates,
    pub alternate: bool,
}

pub(crate) fn valid_model(model: &str) -> bool {
    !(model.chars().count() > 80
        || model
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'')))
}
pub(crate) fn valid_effort(engine: Engine, effort: &str) -> bool {
    matches!(effort, "" | "low" | "medium" | "high" | "xhigh" | "max")
        || engine == Engine::Codex && matches!(effort, "minimal" | "ultra")
}
pub(crate) fn engine_named(name: &str) -> Option<Engine> {
    Engine::ALL.into_iter().find(|e| e.key() == name)
}

/// The variant `name` from the bytes of its `variant.conf` and its `templates`, without reading
/// the disk; templates of a type out of `STAGES` are dropped. An invalid one gives its warnings.
pub fn parse(name: &str, bytes: &[u8], mut templates: Templates) -> Result<Variant, Vec<String>> {
    let invalid = |field: &str| vec![format!("Variante {name}: valor inválido em {field}")];
    if !jira_id_valid(name) || name == "padrao" || name.chars().count() > 40 {
        return Err(invalid("nome"));
    }
    let loaded = scan_keys(VARIANT_KEYS, name.as_bytes(), bytes).0;
    if !loaded.warnings.is_empty() {
        // The warnings of the reader speak of `nick.conf`, where a missing key takes its default;
        // a variant without every key in the `KEY="valor"` form stays out of the draw.
        let bad: Vec<_> = VARIANT_KEYS
            .iter()
            .map(|k| k.name)
            .filter(|k| !loaded.values.iter().any(|(name, _)| name == k))
            .collect();
        return Err(vec![format!(
            "Variante {name}: variant.conf sem {} no formato KEY=\"valor\"; fica fora do sorteio",
            if bad.is_empty() {
                "todas as chaves".to_string()
            } else {
                bad.join(", ")
            }
        )]);
    }
    let get = |field: &str| {
        loaded
            .values
            .iter()
            .find(|(k, _)| *k == field)
            .and_then(|(_, v)| std::str::from_utf8(v).ok())
            .ok_or_else(|| invalid(field))
    };
    let engine = engine_named(get("ENGINE")?).ok_or_else(|| invalid("ENGINE"))?;
    let stages = get("STAGES")?
        .split(',')
        .map(|s| {
            Stage::ALL
                .into_iter()
                .find(|t| t.key() == s)
                .ok_or_else(|| invalid("STAGES"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let model = get("MODEL")?;
    if !valid_model(model) {
        return Err(invalid("MODEL"));
    }
    let effort = get("EFFORT")?;
    if !valid_effort(engine, effort) {
        return Err(invalid("EFFORT"));
    }
    let alternate = get("ALTERNATE")?
        .parse()
        .map_err(|_| invalid("ALTERNATE"))?;
    templates.retain(|k, _| stages.contains(&k.stage()));
    Ok(Variant {
        name: name.into(),
        engine,
        stages,
        model: model.into(),
        effort: effort.into(),
        templates,
        alternate,
    })
}
/// The valid variants of `.nick/variants/` of `project` and the warnings of the invalid ones and
/// of the ignored templates. No folder: nothing and no warning.
pub fn load_all(project: &Path) -> (Vec<Variant>, Vec<String>) {
    let mut vs = vec![];
    let mut warnings = vec![];
    let entries = match fs::read_dir(project.join(".nick/variants")) {
        Ok(e) => e,
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                warnings.push(format!("Variantes: {e}"))
            }
            return (vs, warnings);
        }
    };
    for entry in entries {
        let dir = match entry {
            Ok(e) => e.path(),
            Err(e) => {
                warnings.push(e.to_string());
                continue;
            }
        };
        if !dir.is_dir() {
            continue;
        }
        let name = dir.file_name().unwrap().to_string_lossy();
        let mut read = || -> Result<_, Vec<String>> {
            let error = |e| vec![format!("Variante {name}: {e}")];
            let mut v = parse(
                &name,
                &fs::read(dir.join("variant.conf")).map_err(error)?,
                Templates::new(),
            )?;
            let mut ignored = vec![];
            for kind in StageType::ALL {
                let path = dir.join(format!("{}.md", kind.key()));
                if !path.try_exists().map_err(error)? {
                    continue;
                }
                if !v.stages.contains(&kind.stage()) {
                    ignored.push(kind.key());
                    continue;
                }
                v.templates
                    .insert(kind, fs::read_to_string(path).map_err(error)?.into_bytes());
            }
            if !ignored.is_empty() {
                warnings.push(format!(
                    "Variante {name}: templates fora de STAGES ignorados ({})",
                    ignored.join(", ")
                ))
            }
            Ok(v)
        };
        match read() {
            Ok(v) => vs.push(v),
            Err(e) => warnings.push(e.join(" ")),
        }
    }
    (vs, warnings)
}
/// The variants of `vs` in the draw (`ALTERNATE`) of `stage` and `engine`, by name.
pub fn candidates(vs: &[Variant], stage: Stage, engine: Engine) -> Vec<&Variant> {
    let mut out: Vec<_> = vs
        .iter()
        .filter(|v| v.alternate && v.engine == engine && v.stages.contains(&stage))
        .collect();
    out.sort_by_key(|v| &v.name);
    out
}
/// The identity of a version of a variant: FNV-1a of 64 bits of the engine, the model, the effort
/// and the templates, each field prefixed by its length. Not security, only identity.
pub fn fingerprint(v: &Variant) -> String {
    let mut parts = vec![
        v.engine.key().as_bytes(),
        v.model.as_bytes(),
        v.effort.as_bytes(),
    ];
    for (kind, bytes) in &v.templates {
        parts.extend([kind.key().as_bytes(), bytes.as_slice()]);
    }
    fnv1a(parts)
}

/// FNV-1a of 64 bits of `parts`, each prefixed by its length in bytes (u64 little-endian), so the
/// limits between the parts count: the hash of the `fingerprint` of a variant (NS-91), of a case
/// of repetition and of a prompt (NS-105). Hex of 16 digits. Not security, only identity.
pub(crate) fn fnv1a<'a>(parts: impl IntoIterator<Item = &'a [u8]>) -> String {
    let mut hash = 0xcbf29ce484222325u64;
    for bytes in parts {
        for b in (bytes.len() as u64).to_le_bytes().iter().chain(bytes) {
            hash = (hash ^ u64::from(*b)).wrapping_mul(0x100000001b3)
        }
    }
    format!("{hash:016x}")
}

/// The choice recorded on the opening of an agent: `Outside` (no draw: no variant in test, or a
/// linked session), `Default` (the default drawn), `Accepted` or `Refused` (the variant drawn).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Choice {
    #[default]
    Outside,
    Default,
    Accepted(Variant),
    Refused(Variant),
}
/// The `Variante:` label of an agent with a draw: the name of the variant that ran, `padrão
/// (sorteado)` or `padrão (recusou <nome>)`.
pub(crate) fn draw_label(draw: &str, name: Option<String>) -> String {
    match (draw, name) {
        ("refused", Some(n)) => format!("padrão (recusou {n})"),
        (_, Some(n)) => n,
        _ => "padrão (sorteado)".into(),
    }
}

impl Choice {
    pub(crate) fn label(&self) -> Option<String> {
        match self {
            Self::Outside => None,
            Self::Default => Some(draw_label("accepted", None)),
            Self::Accepted(v) => Some(v.name.clone()),
            Self::Refused(v) => Some(draw_label("refused", Some(v.name.clone()))),
        }
    }

    /// The variant that runs: only an accepted one.
    pub fn selected(&self) -> Option<&Variant> {
        if let Self::Accepted(v) = self {
            Some(v)
        } else {
            None
        }
    }
    /// The model and the effort of the variant that runs.
    pub fn applied(&self) -> Option<Applied> {
        self.selected().map(|v| Applied {
            model: v.model.clone(),
            effort: v.effort.clone(),
        })
    }
}

/// The least of done tickets of each group for a verdict other than `Testar mais`.
pub const VARIANT_MIN_TICKETS: usize = 8;
/// The group of a ticket in a stage and engine, by the agents of that stage: only `Default` and
/// `Variant` enter the comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Default,
    Variant(i64),
    Refused,
    Mixed,
    Outside,
}
/// The group of the agents of a ticket in a stage and engine, as `(variant_id, draw)`.
pub fn group(agents: &[(Option<i64>, Option<&str>)]) -> Group {
    if agents.iter().any(|x| x.1 == Some("refused")) {
        return Group::Refused;
    }
    if agents.is_empty() || agents.iter().any(|x| x.1 != Some("accepted")) {
        return Group::Outside;
    }
    if agents.iter().any(|a| a.0 != agents[0].0) {
        return Group::Mixed;
    }
    agents[0].0.map_or(Group::Default, Group::Variant)
}
/// Whether the refusals pass 20% of the draws of a variant.
pub fn biased(refused: usize, total: usize) -> bool {
    refused > total / 5
}
/// The ratio of the medians (variant / default) and its interval of 90%.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Interval {
    pub point: f64,
    pub low: f64,
    pub high: f64,
}
/// The ratio of the medians of `variant` and `base` with its interval of 90% by bootstrap: 2,000
/// resamples by a xorshift64 of fixed seed, so the same samples always give the same interval.
/// `None` without data or with a zero median.
pub fn interval(variant: &[i64], base: &[i64]) -> Option<Interval> {
    bootstrap(variant, base, |v, b| v / b)
}

pub fn bootstrap(
    variant: &[i64],
    base: &[i64],
    stat: impl Fn(f64, f64) -> f64,
) -> Option<Interval> {
    use crate::quality::median;
    let point = stat(median(variant)?, median(base)?);
    if !point.is_finite() {
        return None;
    }
    let mut state = 0x9e3779b97f4a7c15u64;
    let mut sample = |values: &[i64]| {
        let resampled: Vec<_> = (0..values.len())
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                values[(state % values.len() as u64) as usize]
            })
            .collect();
        median(&resampled).unwrap()
    };
    let mut ratios = Vec::with_capacity(2000);
    for _ in 0..2000 {
        let ratio = stat(sample(variant), sample(base));
        if !ratio.is_finite() {
            return None;
        }
        ratios.push(ratio);
    }
    ratios.sort_by(f64::total_cmp);
    Some(Interval {
        point,
        low: ratios[99].min(point),
        high: ratios[1899].max(point),
    })
}
/// The metrics of a group: done tickets, medians of the consumption of the ticket and of the
/// stage, median of the rounds of Review and means by ticket of the problems by severity, of the
/// interventions and of the reopenings. `None`: no data.
#[derive(Debug, Default, Clone)]
pub struct Summary {
    pub later: Option<f64>,
    pub origins: crate::quality::Origins,
    pub n: usize,
    pub ticket: Option<f64>,
    pub stage: Option<f64>,
    pub rounds: Option<f64>,
    pub severity: Option<[f64; 3]>,
    pub interventions: Option<f64>,
    pub reopened: Option<f64>,
}
/// The suggestion of a comparison: adotar, rejeitar or testar mais.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Verdict {
    Adopt,
    Reject,
    More,
}
/// The verdict of the variant `v` against the default `b`, with its reason, in the order of the
/// plan: small sample, worse quality, interval from 1 up, interval all below 1, the rest.
pub fn verdict(v: &Summary, b: &Summary, ticket: Option<Interval>) -> (Verdict, &'static str) {
    use Verdict::*;
    if v.n.min(b.n) < VARIANT_MIN_TICKETS {
        return (More, "Amostra pequena.");
    }
    if v.rounds.zip(b.rounds).is_some_and(|(x, y)| x > y) {
        return (Reject, "Mais rodadas de Review.");
    }
    if v.severity.zip(b.severity).is_some_and(|(x, y)| x[0] > y[0]) {
        return (Reject, "Mais problemas de gravidade alta.");
    }
    match ticket {
        None => (More, "Sem dados para o intervalo do ticket."),
        Some(i) if i.low >= 1. => (Reject, "O intervalo do ticket não indica economia."),
        Some(i) if i.high < 1. => {
            if v.rounds.zip(b.rounds).is_none() || v.severity.zip(b.severity).is_none() {
                (More, "Faltam dados de qualidade.")
            } else {
                (Adopt, "Economia no ticket sem piora de qualidade.")
            }
        }
        _ => (More, "O intervalo do ticket inclui 1."),
    }
}
/// The data of one done ticket of a group.
#[derive(Debug, Default)]
pub(crate) struct Sample {
    pub later: Option<i64>,
    pub origins: crate::quality::Origins,
    pub ticket: i64,
    pub stage: i64,
    pub rounds: Option<i64>,
    pub severity: Option<[i64; 3]>,
    pub interventions: Option<i64>,
    pub reopened: i64,
}
/// A group being collected: its label, its draws, its refusals and its tickets.
#[derive(Debug, Default)]
pub(crate) struct Arm {
    pub name: String,
    pub draws: usize,
    pub refused: usize,
    pub samples: Vec<Sample>,
}
impl Arm {
    fn values(&self, get: fn(&Sample) -> i64) -> Vec<i64> {
        self.samples.iter().map(get).collect()
    }
    fn summary(&self) -> Summary {
        use crate::quality::median;
        let n = self.samples.len();
        let mean = |xs: Vec<i64>| {
            (n > 0).then(|| xs.into_iter().map(|x| x as f64).sum::<f64>() / n as f64)
        };
        let rounds = self
            .samples
            .iter()
            .map(|s| s.rounds)
            .collect::<Option<Vec<_>>>();
        let severity = (n > 0 && self.samples.iter().all(|s| s.severity.is_some())).then(|| {
            std::array::from_fn(|i| {
                self.samples
                    .iter()
                    .map(|s| s.severity.unwrap()[i] as f64)
                    .sum::<f64>()
                    / n as f64
            })
        });
        let mut origins = crate::quality::Origins::default();
        for sample in &self.samples {
            origins.add(sample.origins);
        }
        Summary {
            origins,
            later: median(
                &self
                    .samples
                    .iter()
                    .filter_map(|s| s.later)
                    .collect::<Vec<_>>(),
            ),
            n,
            ticket: median(&self.values(|s| s.ticket)),
            stage: median(&self.values(|s| s.stage)),
            rounds: rounds.and_then(|v| median(&v)),
            severity,
            interventions: self
                .samples
                .iter()
                .map(|s| s.interventions)
                .collect::<Option<Vec<_>>>()
                .and_then(mean),
            reopened: mean(self.values(|s| s.reopened)),
        }
    }
}
/// A variant against the default of its stage and engine.
#[derive(Debug, Clone)]
pub struct Comparison {
    pub name: String,
    pub summary: Summary,
    pub ticket: Option<Interval>,
    pub stage: Option<Interval>,
    pub draws: usize,
    pub refused: usize,
    pub decision: (Verdict, &'static str),
}
/// The comparison of a stage and engine: the default and each variant drawn.
#[derive(Debug, Default, Clone)]
pub struct Section {
    pub baseline: Summary,
    pub groups: Vec<Comparison>,
}
impl Section {
    pub(crate) fn compare(mut arms: BTreeMap<Option<i64>, Arm>) -> Self {
        let base = arms.remove(&None).unwrap_or_default();
        let baseline = base.summary();
        let groups = arms
            .into_values()
            .map(|arm| {
                let summary = arm.summary();
                let ticket = interval(&arm.values(|s| s.ticket), &base.values(|s| s.ticket));
                let stage = interval(&arm.values(|s| s.stage), &base.values(|s| s.stage));
                let decision = verdict(&summary, &baseline, ticket);
                Comparison {
                    name: arm.name,
                    summary,
                    ticket,
                    stage,
                    draws: arm.draws,
                    refused: arm.refused,
                    decision,
                }
            })
            .collect();
        Self { baseline, groups }
    }
}
/// What the dialog `u` shows: the sections by `(stage, engine)` (project) and the `Variante:`
/// label by `(stage, engine)` (ticket and agent).
#[derive(Debug, Default, Clone)]
pub struct VariantReport {
    pub sections: BTreeMap<(String, String), Section>,
    pub labels: BTreeMap<(String, String), String>,
    /// NS-96: the suite before the Review, by the engine of the Review (project).
    pub suite: BTreeMap<String, SuiteSection>,
    pub origins: BTreeMap<String, SuiteSection>,
    /// NS-108: the rejected rounds that went back to the Development, by its engine (project).
    pub givebacks: BTreeMap<String, SuiteSection>,
}
/// The done tickets whose Reviews all got the result of the suite, and the ones whose Reviews were
/// all asked to run it (NS-109, only when there is any), against the ones whose Reviews got nothing
/// (the baseline), and how many are of no group (`mixed`, out of it). Of the corrections (NS-108):
/// the done tickets by whether all their rejected rounds went back, with the consumption of the
/// corrections in the place of the one of the stage.
#[derive(Debug, Default, Clone)]
pub struct SuiteSection {
    pub section: Section,
    pub mixed: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    const CONF: &str = "ENGINE=\"codex\"\nSTAGES=\"development\"\nMODEL=\"abc\"\nEFFORT=\"minimal\"\nALTERNATE=\"true\"\n";
    #[test]
    fn definitions() {
        let read = |s: &str| parse("a", s.as_bytes(), Default::default());
        let v = read(CONF).unwrap();
        assert_eq!(fingerprint(&v), "b214f5208557750e");
        for (a, b) in [
            ("codex", "other"),
            ("development", ""),
            ("development", "dev"),
            ("minimal", "bad"),
            ("abc", "a b"),
            ("abc", "a\"b"),
            ("true", "yes"),
            ("MODEL", "OTHER"),
        ] {
            assert!(read(&CONF.replace(a, b)).is_err(), "{a}");
        }
        for (engine, effort, ok) in [
            ("claude", "low", true),
            ("claude", "medium", true),
            ("claude", "high", true),
            ("claude", "xhigh", true),
            ("claude", "max", true),
            ("claude", "", true),
            ("claude", "minimal", false),
            ("claude", "ultra", false),
            ("claude", "none", false),
            ("codex", "minimal", true),
            ("codex", "low", true),
            ("codex", "medium", true),
            ("codex", "high", true),
            ("codex", "xhigh", true),
            ("codex", "max", true),
            ("codex", "ultra", true),
            ("codex", "", true),
            ("codex", "none", false),
            ("codex", "High", false),
        ] {
            let conf = CONF
                .replace("codex", engine)
                .replace("\"minimal\"", &format!("\"{effort}\""));
            assert_eq!(read(&conf).is_ok(), ok, "{engine} {effort}");
        }
        for n in ["padrao", "a/b", "a..b", &"a".repeat(41)] {
            assert!(parse(n, CONF.as_bytes(), Default::default()).is_err());
        }
        let claude = read(&CONF.replace("codex", "claude").replace("minimal", "max")).unwrap();
        let mut all = vec![
            v.clone(),
            claude,
            read(&CONF.replace("true", "false")).unwrap(),
        ];
        assert_eq!(candidates(&all, Stage::Development, Engine::Codex).len(), 1);
        assert!(candidates(&all, Stage::Review, Engine::Codex).is_empty());
        for change in &mut all {
            change
                .templates
                .insert(StageType::Development, b"x".to_vec());
            assert_ne!(fingerprint(change), fingerprint(&v));
        }
        let base = CONF.replace("minimal", "medium");
        for (a, b) in [("abc", "xyz"), ("medium", "high"), ("codex", "claude")] {
            assert_ne!(
                fingerprint(&read(&base).unwrap()),
                fingerprint(&read(&base.replace(a, b)).unwrap())
            );
        }
    }
    #[test]
    fn directory() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path();
        let root = p.join(".nick/variants");
        for _ in 0..2 {
            assert_eq!(load_all(p).0.len() + load_all(p).1.len(), 0);
            fs::create_dir_all(&root).unwrap();
        }
        let dir = root.join("a");
        fs::create_dir(&dir).unwrap();
        assert_eq!(load_all(p).1.len(), 1);
        fs::write(
            dir.join("variant.conf"),
            CONF.replace("MODEL=\"abc\"\n", ""),
        )
        .unwrap();
        assert_eq!(
            load_all(p).1,
            ["Variante a: variant.conf sem MODEL no formato KEY=\"valor\"; fica fora do sorteio"]
        );
        fs::write(dir.join("variant.conf"), CONF).unwrap();
        fs::write(
            dir.join(format!("{}.md", StageType::Review.key())),
            "ignored",
        )
        .unwrap();
        let (vs, w) = load_all(p);
        assert_eq!(w.len(), 1);
        assert!(vs[0].templates.is_empty());
    }
}

#[cfg(test)]
mod comparison_tests {
    use super::*;
    #[test]
    fn groups() {
        use Group::*;
        let a = (Some(1), Some("accepted"));
        let b = (None, Some("accepted"));
        assert_eq!(group(&[a, a]), Variant(1));
        assert_eq!(group(&[b]), Default);
        assert_eq!(group(&[a, b]), Mixed);
        assert_eq!(group(&[a, (None, Some("refused"))]), Refused);
        assert_eq!(group(&[a, (None, None)]), Outside);
        assert_eq!(group(&[]), Outside);
    }
    #[test]
    fn estimates() {
        let a = [10, 15, 20, 25, 30, 40, 50, 60];
        let b = [12, 20, 33, 34, 35, 36, 37, 38];
        let i = interval(&a, &b).unwrap();
        assert_eq!(Some(i), interval(&a, &b));
        assert!(i.low <= i.point && i.point <= i.high);
        assert!(interval(&a, &[0; 8]).is_none());
        assert!(!biased(1, 5));
        assert!(biased(2, 9));
    }
    #[test]
    fn decisions() {
        use Verdict::*;
        let base = Summary {
            n: 8,
            rounds: Some(2.),
            severity: Some([1., 0., 0.]),
            ..Default::default()
        };
        let mut v = base.clone();
        let test = |v: &Summary, l, h| {
            verdict(
                v,
                &base,
                Some(Interval {
                    low: l,
                    high: h,
                    point: l,
                }),
            )
            .0
        };
        assert_eq!(test(&v, 0.7, 0.8), Adopt);
        assert_eq!(test(&v, 0.7, 1.), More);
        assert_eq!(test(&v, 0.7, 1.2), More);
        assert_eq!(test(&v, 1., 1.2), Reject);
        v.n = 7;
        assert_eq!(test(&v, 1., 1.2), More);
        v.n = 8;
        v.rounds = Some(3.);
        assert_eq!(test(&v, 0.7, 0.8), Reject);
        v.rounds = Some(2.);
        v.severity = Some([2., 0., 0.]);
        assert_eq!(test(&v, 0.7, 0.8), Reject);
        v.severity = None;
        assert_eq!(test(&v, 0.7, 0.8), More);
    }
}

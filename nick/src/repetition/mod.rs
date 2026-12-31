//! NS-105: the controlled repetition (docs/repeticao.md; .nick/HISTORY.md, NS-105). For PO, Tech
//! Leader and Review, a case (`case.rs`) is run with the default and some variants of the NS-91,
//! several times each, without interaction, from the same state of the project and the same
//! answers, each run in a shallow temporary git repository out of the project (`git.rs`), with
//! its consumption measured by the readers of the NS-90 and limits of quota (`quota.rs`).

pub mod case;
pub mod evaluate;
pub mod git;
pub mod judge;
pub mod quota;
pub mod result;
pub mod round;

use crate::agents::Engine;
use crate::exec::{self, Waited};
use crate::launch::RenderRequest;
use crate::launcher::{self, Host};
use crate::stages::StageType;
use crate::usage::{QuotaSample, ReadStatus, Reading, Totals};
use crate::variants::{Applied, Variant};
use std::ffi::OsStr;
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

/// The fingerprint of the final prompt (`variants::fnv1a`), in `repetition_runs`: the same for
/// the default and a variant without a template of its own.
pub fn prompt_fingerprint(prompt: &str) -> String {
    crate::variants::fnv1a([prompt.as_bytes()])
}

/// The prompt file of a run, in its output dir.
pub const PROMPT_FILE: &str = "prompt.md";
/// The output of the agent, in its output dir.
pub const OUTPUT_FILE: &str = "saida.md";
/// The changes of the agent in the temporary repository, against the base.
pub const DIFF_FILE: &str = "alteracoes.diff";
/// The stderr of the agent.
pub const STDERR_FILE: &str = "stderr.txt";
/// How often a running agent is looked at (its exit, the time limit, the Ctrl+C).
const POLL: Duration = Duration::from_millis(50);

/// The folder of the outputs of the runs (`run-<id>/`), in the state dir of the nick.
pub fn output_root(state_dir: &Path) -> PathBuf {
    state_dir.join("repeticao")
}

/// The folder of the temporary repositories, in the folder of the outputs.
pub fn tmp_root(state_dir: &Path) -> PathBuf {
    output_root(state_dir).join("tmp")
}

/// How a run ended (`repetition_runs.result`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunResult {
    Ok,
    /// With the reason.
    Failed(String),
    Timeout,
    /// The Ctrl+C of the operator.
    Stopped,
}

impl RunResult {
    /// The key in the database.
    pub fn key(&self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Failed(_) => "failed",
            Self::Timeout => "timeout",
            Self::Stopped => "stopped",
        }
    }

    /// The reason in the database.
    pub fn reason(&self) -> Option<String> {
        match self {
            Self::Failed(reason) => Some(reason.clone()),
            Self::Timeout => Some("passou do TIMEOUT_MINUTES".into()),
            Self::Stopped => Some("interrompida pelo operador (Ctrl+C)".into()),
            Self::Ok => None,
        }
    }
}

/// The consumption of a run, by the readers of the NS-90. `totals` is `None` when the session
/// was not found or could not be read: "sem dados", never 0.
#[derive(Debug, Default)]
pub struct Measure {
    pub session_id: Option<String>,
    pub totals: Option<Totals>,
    /// The samples of the quota of the rollout of codex (empty for claude).
    pub quotas: Vec<QuotaSample>,
}

/// What a run gave.
#[derive(Debug)]
pub struct Ran {
    pub result: RunResult,
    /// Empty when the prompt was not rendered.
    pub prompt_fingerprint: String,
    pub measure: Measure,
    /// What went wrong besides the result (an artifact of the run that could not be written), for
    /// the line of the run.
    pub warnings: Vec<String>,
}

/// What every run of a round shares.
pub struct Runner<'a> {
    pub reads: &'a [crate::jail::ReadLink],
    pub host: &'a Host,
    pub git: &'a git::Git,
    /// The state dir of the nick (`paths::state_dir`).
    pub state_dir: &'a Path,
    /// The Ctrl+C of the operator.
    pub cancel: &'a AtomicBool,
    /// More environment for the agent (none in production: the fakes of the tests).
    pub env: Vec<(String, String)>,
}

/// One run of `case` with `variant` (`None`: the default) from `resolved` into `out`, its output
/// dir: the temporary repository (`git::prepare`, with `nick_conf`, the bytes of the `nick.conf`
/// the operator confirmed the round with (`launcher::config_bytes`, read once per round), and,
/// in the Review, the plan of the case), the prompt (`launcher::render` with the template of the
/// variant, its log in `out`, plus the block), the command (`launcher::prepare_headless`), the
/// agent without a terminal until it ends, `timeout` passes (SIGKILL in its group) or the Ctrl+C,
/// then the diff, the output and the consumption; the temporary repository is removed at the end.
#[allow(clippy::too_many_arguments)]
pub fn run_once(
    runner: &Runner,
    case: &case::Case,
    variant: Option<&Variant>,
    resolved: &git::Resolved,
    nick_conf: &[u8],
    session_id: &str,
    out: &Path,
    timeout: Duration,
) -> Ran {
    let mut ran = Ran {
        result: RunResult::Ok,
        prompt_fingerprint: String::new(),
        measure: Measure::default(),
        warnings: Vec::new(),
    };
    if let Err(reason) = run_into(
        runner, case, variant, resolved, nick_conf, session_id, out, timeout, &mut ran,
    ) {
        ran.result = RunResult::Failed(reason);
    }
    ran
}

#[allow(clippy::too_many_arguments)]
fn run_into(
    runner: &Runner,
    case: &case::Case,
    variant: Option<&Variant>,
    resolved: &git::Resolved,
    nick_conf: &[u8],
    session_id: &str,
    out: &Path,
    timeout: Duration,
    ran: &mut Ran,
) -> Result<(), String> {
    let written = |path: &Path, err: std::io::Error| {
        format!("Não consegui gravar {}: {err}.", path.display())
    };
    fs::create_dir_all(out).map_err(|e| written(out, e))?;
    let id = case.jira_id.clone();
    let extra = git::Extra {
        nick_conf: nick_conf.to_vec(),
        plan: case
            .plan
            .as_ref()
            .map(|plan| (id.clone(), plan.as_bytes().to_vec())),
    };
    let temp = git::prepare(runner.git, &tmp_root(runner.state_dir), resolved, &extra)?;
    let repo = fs::canonicalize(&temp.repo)
        .map_err(|e| format!("Não consegui abrir {}: {e}.", temp.repo.display()))?;

    let rendered = launcher::render(
        &repo,
        &RenderRequest {
            template: variant.and_then(|v| v.templates.get(&case.kind).cloned()),
            kind: case.kind,
            answers: answers(case),
            logs_dir: Some(out.to_path_buf()),
            checks: None,
            giveback: None,
        },
        runner.host,
    )?;
    let prompt = crate::prompt::without_questions(&rendered.prompt, case.answers.as_deref());
    let prompt_file = out.join(PROMPT_FILE);
    fs::write(&prompt_file, &prompt).map_err(|e| written(&prompt_file, e))?;
    ran.prompt_fingerprint = prompt_fingerprint(&prompt);

    let applied = variant.map(|v| Applied {
        model: v.model.clone(),
        effort: v.effort.clone(),
    });
    let command = launcher::prepare_headless(
        &repo,
        case.engine,
        prompt.as_bytes(),
        applied.as_ref(),
        session_id,
        runner.host,
        runner.reads,
    )?;
    let stdout = execute(
        runner,
        command,
        case.engine,
        &repo,
        session_id,
        out,
        timeout,
        ran,
    )?;
    if ran.result == RunResult::Ok {
        ran.result = match output(case, &repo, &stdout) {
            Ok(text) => match fs::write(out.join(OUTPUT_FILE), text) {
                Ok(()) => RunResult::Ok,
                Err(e) => RunResult::Failed(written(&out.join(OUTPUT_FILE), e)),
            },
            Err(reason) => RunResult::Failed(reason),
        };
    }
    let diff_file = out.join(DIFF_FILE);
    let diff = git::diff(runner.git, &repo, &resolved.base)
        .and_then(|diff| fs::write(&diff_file, diff).map_err(|e| written(&diff_file, e)));
    if let Err(reason) = diff {
        let warning = format!("o diff das alterações não foi gravado: {reason}");
        if ran.result == RunResult::Ok {
            ran.result = RunResult::Failed(warning);
        } else {
            ran.warnings.push(warning);
        }
    }
    drop(temp);
    Ok(())
}

/// The answers of the form of the type, from the case.
fn answers(case: &case::Case) -> Vec<(&'static str, String)> {
    let description = case.description.clone().unwrap_or_default();
    match case.kind {
        StageType::TechLeader => vec![
            ("--jira-id", case.jira_id.clone()),
            ("--title", case.title.clone()),
            ("--description", description),
        ],
        StageType::Review => vec![("--jira-id", case.jira_id.clone())],
        _ => vec![
            ("--title", case.title.clone()),
            ("--description", description),
        ],
    }
}

/// The output of the agent: the plan or the review it wrote in the temporary repository, or the
/// text of the PO (the `result` of the JSON of claude, the last message of codex in its `--json`).
fn output(case: &case::Case, repo: &Path, stdout: &[u8]) -> Result<Vec<u8>, String> {
    let file = match case.kind {
        StageType::TechLeader => crate::docs::plan_path(&case.jira_id),
        StageType::Review => crate::docs::review_path(&case.jira_id),
        _ if case.engine == Engine::Claude => {
            return serde_json::from_slice::<serde_json::Value>(stdout)
                .ok()
                .and_then(|json| json["result"].as_str().map(|r| r.as_bytes().to_vec()))
                .filter(|r| !r.is_empty())
                .ok_or_else(|| "o agente não deu o campo result do JSON".to_string());
        }
        _ => {
            return codex_last_message(stdout)
                .map(String::into_bytes)
                .ok_or_else(|| "o agente não deu a última mensagem no --json".to_string());
        }
    };
    match read_inside(repo, &file) {
        Ok(Some(text)) if !text.is_empty() => Ok(text),
        Ok(_) => Err(format!("o agente não gravou {file}")),
        Err(reason) => Err(reason),
    }
}

/// `relative` (a path with `/`, as `docs::plan_path` gives it) under `root`, read by the nick
/// without following a link in **any** component (`openat` with `O_NOFOLLOW`, a folder at a
/// time from `root`, which the nick made) and only when it is a regular file (opened with
/// `O_NONBLOCK`, so a fifo does not hold the read), up to `case::MAX_FILE_BYTES`: the agent wrote
/// it, and a link would copy into the output what the nick can read and the agent (in the jail)
/// cannot. `Ok(None)`: it does not exist.
fn read_inside(root: &Path, relative: &str) -> Result<Option<Vec<u8>>, String> {
    use nix::errno::Errno;
    use nix::fcntl::{OFlag, openat};
    use nix::sys::stat::Mode;
    use std::io::Read;
    let refused = || {
        format!(
            "{relative} não é um arquivo comum dentro do repositório (link ou arquivo especial)"
        )
    };
    let opened = |err: Errno| match err {
        Errno::ENOENT => Ok(None),
        Errno::ELOOP | Errno::ENOTDIR | Errno::ENXIO => Err(refused()),
        err => Err(format!("Não consegui ler {relative}: {err}.")),
    };
    let mut parts: Vec<&str> = relative.split('/').filter(|p| !p.is_empty()).collect();
    let Some(name) = parts.pop() else {
        return Err(refused());
    };
    if parts.iter().chain([&name]).any(|p| *p == "..") {
        return Err(refused());
    }
    let mut dir: std::os::fd::OwnedFd = fs::File::open(root)
        .map_err(|e| format!("Não consegui abrir {}: {e}.", root.display()))?
        .into();
    let folder = OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC;
    for part in parts {
        dir = match openat(&dir, part, folder, Mode::empty()) {
            Ok(fd) => fd,
            Err(err) => return opened(err),
        };
    }
    let flags = OFlag::O_RDONLY | OFlag::O_NOFOLLOW | OFlag::O_NONBLOCK | OFlag::O_CLOEXEC;
    let file = match openat(&dir, name, flags, Mode::empty()) {
        Ok(fd) => fs::File::from(fd),
        Err(err) => return opened(err),
    };
    let meta = file
        .metadata()
        .map_err(|e| format!("Não consegui ler {relative}: {e}."))?;
    if !meta.is_file() {
        return Err(refused());
    }
    let mut bytes = Vec::new();
    file.take(case::MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Não consegui ler {relative}: {e}."))?;
    if bytes.len() as u64 > case::MAX_FILE_BYTES {
        return Err(format!(
            "{relative} passa de {} KiB",
            case::MAX_FILE_BYTES / 1024
        ));
    }
    Ok(Some(bytes))
}

/// The last message of codex in its `--json` (spike F0): the text of the last `item.completed` of
/// type `agent_message` with the phase `final_answer`, or, without one, of the last
/// `agent_message`; `None` when there is none or it is empty.
fn codex_last_message(stdout: &[u8]) -> Option<String> {
    let messages: Vec<(bool, String)> = stdout
        .split(|b| *b == b'\n')
        .filter_map(|line| {
            let event: serde_json::Value = serde_json::from_slice(line).ok()?;
            let item = &event["item"];
            (event["type"] == "item.completed" && item["type"] == "agent_message")
                .then(|| item["text"].as_str())
                .flatten()
                .filter(|text| !text.trim().is_empty())
                .map(|text| (item["phase"] == "final_answer", text.to_string()))
        })
        .collect();
    messages
        .iter()
        .rev()
        .find(|(last, _)| *last)
        .or_else(|| messages.last())
        .map(|(_, text)| text.clone())
}

/// The id of the session of codex: the `thread_id` of the `thread.started` of its `--json`.
fn codex_thread(stdout: &[u8]) -> Option<String> {
    stdout.split(|b| *b == b'\n').find_map(|line| {
        let event: serde_json::Value = serde_json::from_slice(line).ok()?;
        (event["type"] == "thread.started")
            .then(|| event["thread_id"].as_str().map(String::from))
            .flatten()
    })
}

/// The consumption of the run: the session of claude (`claude::conversation_file` of the
/// physical temporary repository) or the rollout of codex (`codex::index::thread` of the id of
/// `thread.started`), read by the NS-90 and summed by `Totals::add`. Nothing goes to
/// `usage_sessions`.
fn measure(host: &Host, engine: Engine, repo: &Path, session_id: &str, stdout: &[u8]) -> Measure {
    let (session, reading) = match engine {
        Engine::Claude => {
            let reading = launcher::claude_config_dir(host).ok().map(|dir| {
                let file = crate::claude::conversation_file(
                    &dir,
                    repo.as_os_str(),
                    OsStr::new(session_id),
                );
                crate::claude::usage::read(&file)
            });
            (Some(session_id.to_string()), reading)
        }
        Engine::Codex => {
            let id = codex_thread(stdout);
            let reading = id.as_deref().and_then(|id| {
                let index = launcher::codex_index(host).ok()?;
                let rollout = crate::codex::index::thread(&index, id).ok()??.rollout?;
                Some(crate::codex::usage::read(&rollout))
            });
            (id, reading)
        }
    };
    let mut m = Measure {
        session_id: session,
        ..Measure::default()
    };
    if let Some(reading) = reading {
        m.totals = totals(&reading, engine);
        m.quotas = reading.quotas;
    }
    m
}

/// The sum of the calls of a reading; `None` when it could not be read or has no call.
fn totals(reading: &Reading, engine: Engine) -> Option<Totals> {
    if reading.status == ReadStatus::Unreadable || reading.calls.is_empty() {
        return None;
    }
    let mut t = Totals::default();
    for call in reading.calls.values() {
        t.add(call, engine.key(), reading.status == ReadStatus::Partial);
    }
    Some(t)
}

#[allow(clippy::too_many_arguments)]
fn execute(
    runner: &Runner,
    mut command: launcher::AgentCommand,
    engine: Engine,
    repo: &Path,
    session_id: &str,
    out: &Path,
    timeout: Duration,
    ran: &mut Ran,
) -> Result<Vec<u8>, String> {
    let written = |path: &Path, err: std::io::Error| {
        format!("Não consegui gravar {}: {err}.", path.display())
    };
    ran.warnings.append(&mut command.warnings);
    let stdout_file = out.join(match engine {
        Engine::Claude => "stdout.json",
        Engine::Codex => "stdout.jsonl",
    });
    let stderr_file = out.join(STDERR_FILE);
    let stdout = fs::File::create(&stdout_file).map_err(|e| written(&stdout_file, e))?;
    let stderr = fs::File::create(&stderr_file).map_err(|e| written(&stderr_file, e))?;
    let mut built = launcher::headless_command(command, runner.host);
    built
        .envs(runner.env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .process_group(0);
    let mut child = built
        .spawn()
        .map_err(|e| format!("O agente não pôde ser executado: {e}."))?;
    let waited = exec::wait(
        &mut child,
        Instant::now() + timeout,
        POLL,
        Some(runner.cancel),
    );

    // The result and the measure first: a failure of an artifact below (the output, the diff)
    // never loses what the agent spent nor turns a timeout or a Ctrl+C into another result.
    let stdout = fs::read(&stdout_file).unwrap_or_default();
    ran.measure = measure(runner.host, engine, repo, session_id, &stdout);
    ran.result = match waited {
        Waited::TimedOut => RunResult::Timeout,
        Waited::Cancelled => RunResult::Stopped,
        Waited::Exited(status) if !status.success() => RunResult::Failed(match status.code() {
            Some(code) => format!("o agente terminou com o código {code}"),
            None => "o agente terminou por um sinal".to_string(),
        }),
        Waited::Exited(_) => RunResult::Ok,
    };
    Ok(stdout)
}

#[allow(clippy::too_many_arguments)]
fn judge_call(
    runner: &Runner,
    judge: &judge::Judge,
    conf: &[u8],
    session_id: &str,
    out: &Path,
    timeout: Duration,
    prompt: &str,
    ran: &mut Ran,
) -> Result<serde_json::Value, String> {
    let err = |e: std::io::Error| format!("erro nos arquivos do juiz: {e}");
    fs::create_dir_all(out).map_err(err)?;
    let root = tmp_root(runner.state_dir);
    fs::create_dir_all(&root).map_err(err)?;
    let temp = tempfile::tempdir_in(root).map_err(err)?;
    let dir = fs::canonicalize(temp.path()).map_err(err)?;
    fs::write(out.join(PROMPT_FILE), prompt).map_err(err)?;
    fs::write(dir.join(PROMPT_FILE), prompt).map_err(err)?;
    if judge.engine == Engine::Codex {
        fs::write(dir.join("schema.json"), judge::SCHEMA).map_err(err)?;
    }
    let command = launcher::prepare_judge(
        &dir,
        judge,
        prompt.as_bytes(),
        session_id,
        runner.host,
        conf,
    )?;
    let stdout = execute(
        runner,
        command,
        judge.engine,
        &dir,
        session_id,
        out,
        timeout,
        ran,
    )?;
    if ran.result != RunResult::Ok {
        return Ok(serde_json::Value::Null);
    }
    let invalid = "resposta do juiz inválida";
    let bytes = match judge.engine {
        Engine::Claude => {
            let json: serde_json::Value = serde_json::from_slice(&stdout).map_err(|_| invalid)?;
            if json["is_error"] == true {
                return Err(invalid.into());
            }
            json["structured_output"].to_string().into_bytes()
        }
        Engine::Codex => read_inside(&dir, "resposta.json")?.ok_or(invalid)?,
    };
    fs::write(out.join("resposta.json"), &bytes).map_err(err)?;
    if judge.engine == Engine::Codex && !judge::tool_free(&stdout) {
        return Err("registro do juiz inválido ou com uso de ferramenta".into());
    }
    serde_json::from_slice(&bytes).map_err(|_| invalid.into())
}

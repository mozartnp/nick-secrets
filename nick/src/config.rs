//! The project config of the nick (`.nick/nick.conf` in the cwd of the project), read in Rust
//! (NS-77): the registry of the keys, the reader, and, since the NS-82 (the end of bin/nick-init
//! and of lib/config/), what is written there, pure: the skeleton of a new config (`skeleton`),
//! the rule of an answer of the form (`answer`) and the change of the lines of an existing one
//! (`locate`, `update`). The file is written only by docs.rs.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

pub(crate) fn project_value(project: &Path, key: &str) -> Option<Vec<u8>> {
    let bytes = std::fs::read(project.join(CWD_FILE_NAME)).ok()?;
    load(CWD_FILE_NAME.as_bytes(), &bytes)
        .values
        .into_iter()
        .find_map(|(name, value)| (name == key).then_some(value))
}

/// One key of the nick config: its name, the default the skeleton writes and the missing-key
/// warning suggests, the key-specific text of the warnings (empty when it has none) and, since
/// the NS-82 (the end of lib/config/keys.sh), the comment of the skeleton and the label of its
/// field in the form of the TUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub name: &'static str,
    pub default: &'static str,
    pub note: &'static str,
    /// The comment above the key in the skeleton, without the `# ` of each line (`skeleton` adds
    /// it). Copied byte by byte from the keys.sh of before the NS-82; no line ends in a space, a
    /// tab or a CR (the text hooks of the target team).
    pub comment: &'static str,
    /// The label of its field in the form (PT-BR): the form shows `<label> (<KEY>)`.
    pub label: &'static str,
}

/// Every key of the nick config, in the order of the skeleton: the one registry of the keys since
/// the NS-82 (until then lib/config/keys.sh had them too, with the skeleton comments, and
/// nick/tests/config_registry.rs guarded both). A new key goes in here only, with its name,
/// default, note, comment and label; the skeleton, the form and the warnings come from it. A
/// toggle key ends in _ENABLED (`is_toggle`) and defaults to "false" ("true" only TDD_ENABLED and
/// REVIEW_CHECKS_VENV_ENABLED); a text key defaults to "". Only nine keys have a note, each
/// because the generic text would mislead: PRODUCTION_ENABLED (its off default removes a PO
/// question), TDD_ENABLED and, since the NS-109, REVIEW_CHECKS_VENV_ENABLED (on by default), since
/// the NS-103, ALERT_FACTOR and ALERT_MIN_TICKETS, since the NS-94, INSTRUCTIONS_CLEANUP_DAYS and
/// INSTRUCTIONS_CLEANUP_GROWTH, since the NS-96, REVIEW_CHECKS_TIMEOUT and, since the NS-108,
/// CONTEXT_LIMIT (empty is a number, not "off": the note says which). The note of a text key is
/// also the hint of its empty field in the form (ui.rs).
pub const NICK_KEYS: &[Key] = &[
    Key {
        name: "STACK_DESCRIPTION",
        default: "",
        note: "",
        comment: r#"STACK_DESCRIPTION: stack técnica usada no prompt do Tech Leader/Desenvolvimento
(texto livre, sem ponto final no fim — o template já adiciona).
Exemplo: STACK_DESCRIPTION="Django avançado, django-tenants, Django ORM, PostgreSQL, pytest e TDD""#,
        label: "Stack técnica",
    },
    Key {
        name: "SENTRY_ENABLED",
        default: "false",
        note: "",
        comment: r#"SENTRY_ENABLED: "true" se esse projeto usa Sentry — a opção "PO - Criar ticket a partir
do Sentry" aparece no menu principal (o PO busca o issue pelo MCP do Sentry do .mcp.json
do projeto alvo), e os prompts de PO e Tech Leader passam a mencionar links de erro
externo. Padrão é opt-in: vazio ou "false" esconde a opção e tira a menção dos prompts."#,
        label: "Usa Sentry",
    },
    Key {
        name: "PERMISSION_ENABLED",
        default: "false",
        note: "",
        comment: r#"PERMISSION_ENABLED: "true" se esse projeto tem um sistema de permissões — o PO passa a
avaliar, pra cada pedido, se será necessário adicionar uma nova permissão. Padrão é
opt-in: vazio ou "false" tira essa pergunta do prompt do PO."#,
        label: "Tem sistema de permissões",
    },
    Key {
        name: "JIRA_ENABLED",
        default: "false",
        note: "",
        comment: r#"JIRA_ENABLED: "true" se esse projeto tem o MCP do Jira configurado (.mcp.json do
projeto alvo) — só então a opção "PO - Criar ticket a partir do Jira" aparece no menu
principal. Padrão é opt-in: vazio ou "false" esconde a opção do menu."#,
        label: "Tem o MCP do Jira",
    },
    Key {
        name: "JIRA_URL",
        default: "",
        note: "",
        comment: r#"JIRA_URL: base dos links do Jira (ex: https://empresa.atlassian.net/jira/browse/). O nick
monta o link de cada ticket e épico com ID do Jira como base + ID e o mostra no painel e
nos formulários das etapas. Guardada exatamente como digitada. Vazio: sem link."#,
        label: "URL base dos links do Jira",
    },
    Key {
        name: "PRODUCTION_ENABLED",
        default: "false",
        note: "a pergunta de impacto em produção está desligada no prompt do PO. Use \"true\" \
               para ligá-la ou \"false\" para mantê-la desligada.",
        comment: r#"PRODUCTION_ENABLED: "true" se esse projeto já está em produção — o PO passa a avaliar,
pra cada pedido, se existe impacto em produção. Padrão é opt-in: vazio ou "false" tira
essa pergunta do prompt do PO. Ligue ("true") quando o projeto entrar em produção."#,
        label: "Está em produção",
    },
    Key {
        name: "TDD_ENABLED",
        default: "true",
        note: "a metodologia TDD continua ligada nos prompts de Tech Leader, Desenvolvimento e \
               Review. Use \"false\" só em projeto sem testes automatizados.",
        comment: r#"TDD_ENABLED: "true" mantém a metodologia TDD nos prompts de Tech Leader, Desenvolvimento
e Review. Use "false" só em projeto sem testes automatizados (ex: site em HTML estático):
o plano passa a dizer como cada critério de aceite será verificado, e a suíte só roda se
existir. Ao contrário das outras chaves *_ENABLED, vazio ou valor inválido mantêm a TDD
ligada — só "false" desliga."#,
        label: "Metodologia TDD",
    },
    Key {
        name: "JAIL_ENABLED",
        default: "false",
        note: "",
        comment: r#"JAIL_ENABLED: "true" roda o claude de todas as etapas dentro do sandbox ai-jail: escrita
só no diretório do projeto, o resto do sistema somente leitura e ~/.ssh, ~/.gnupg, ~/.aws
e dados de navegador escondidos. Precisa do ai-jail e, no Linux, do bubblewrap (bwrap),
instalados por você — veja a seção "Requisitos" de docs/ai-jail.md (o nick
avisa ao abrir se falta algo) e a seção "Sandbox (ai-jail)" do README. Se ligada e a jail
não funcionar nesta máquina, o nick não abre o agente e mostra o erro. A rede da jail é
filtrada, e ela libera os MCPs remotos: mcp.atlassian.com quando JIRA_ENABLED="true" e
mcp.sentry.dev quando SENTRY_ENABLED="true". Padrão é opt-in: vazio ou "false" roda o
claude direto, como antes."#,
        label: "Rodar o agente na jail (ai-jail)",
    },
    Key {
        name: "JAIL_CLIPBOARD",
        default: "",
        note: "",
        comment: r#"JAIL_CLIPBOARD: só vale com JAIL_ENABLED="true". Quanto do terminal e do clipboard a jail
libera; o nick mostra o nível a cada execução:
  "restrito": não dá pra copiar de dentro do claude;
  "medio" (ou vazio, o padrão): copia (--terminal-passthrough do ai-jail), mas o agente
  pode escrever no seu clipboard e mandar sequências de controle ao terminal;
  "brando": copia e o Ctrl+V do claude cola (--terminal-passthrough --display), mas o
  agente pode LER o seu clipboard (senhas, tokens) e abrir janelas na sua tela.
Nos três, cole com o botão direito → Colar. Outro valor faz o nick recusar o agente com erro.
Veja a seção "Sandbox (ai-jail)" do README."#,
        label: "Clipboard na jail (restrito, medio ou brando)",
    },
    Key {
        name: "JAIL_FORWARD_PORTS",
        default: "",
        note: "",
        comment: r#"JAIL_FORWARD_PORTS: só vale com JAIL_ENABLED="true". Portas de localhost da sua máquina
que o claude alcança de dentro da jail (--forward-port do ai-jail), separadas por espaço —
ex: o PostgreSQL do Docker que os testes usam. Exemplo:
  JAIL_FORWARD_PORTS="54320 6379"
Cada porta liberada dá ao agente acesso total ao serviço dela. Este arquivo é commitado
com o projeto, então o time inteiro herda a lista. Vazio: nenhuma porta (o localhost da
máquina fica inalcançável). Outro formato faz o nick recusar o agente com erro. Veja a seção
"Sandbox (ai-jail)" do README."#,
        label: "Portas liberadas na jail",
    },
    Key {
        name: "JAIL_ALLOW_HOSTS",
        default: "",
        note: "",
        comment: r#"JAIL_ALLOW_HOSTS: só vale com JAIL_ENABLED="true". Hosts que o claude alcança de dentro
da jail (--allow-host do ai-jail), separados por espaço — ex: a documentação da stack do
projeto. Exemplo:
  JAIL_ALLOW_HOSTS="docs.djangoproject.com tailwindcss.com"
Cada host libera também os subdomínios dele. Já são liberados os hosts dos MCPs ligados
acima e os da lista padrão do nick (nick/src/jail/allow_hosts.txt, com a documentação
do Claude, de Python, Django etc.), embutida no binário: mudá-la exige recompilar (make
install); esta chave não. Este arquivo é commitado com o projeto, então o time
inteiro herda a lista. Vazio: nenhum host além desses. Outro formato (com https://, porta
ou caminho) faz o nick recusar o agente com erro. Veja a seção "Sandbox (ai-jail)" do README."#,
        label: "Hosts liberados na jail",
    },
    Key {
        name: "ALERT_FACTOR",
        default: "",
        note: "vazio usa o padrão 2: alerta quando o ticket passa de 2× a mediana do histórico.",
        label: "Fator de alerta",
        comment: "ALERT_FACTOR: Multiplicador da mediana, maior que 1. Use ponto ou vírgula. Vazio usa 2.",
    },
    Key {
        name: "ALERT_MIN_TICKETS",
        default: "",
        note: "vazio usa o padrão 8: só alerta com pelo menos 8 tickets concluídos no histórico.",
        label: "Histórico mínimo",
        comment: "ALERT_MIN_TICKETS: Número mínimo de tickets concluídos para alertar, pelo menos 3. Vazio usa 8.",
    },
    Key {
        name: "INSTRUCTIONS_CLEANUP_DAYS",
        default: "",
        note: "vazio usa o padrão 90: a limpeza das instruções fica pendente 90 dias depois da \
               última.",
        label: "Dias entre limpezas",
        comment: "INSTRUCTIONS_CLEANUP_DAYS: Dias entre limpezas das instruções do projeto, pelo menos 1. Vazio usa 90.",
    },
    Key {
        name: "INSTRUCTIONS_CLEANUP_GROWTH",
        default: "",
        note: "vazio usa o padrão 25: a limpeza das instruções fica pendente quando elas \
               crescem 25% desde a última.",
        label: "Crescimento para limpar (%)",
        comment: "INSTRUCTIONS_CLEANUP_GROWTH: Crescimento das instruções, em %, para pedir a limpeza, de 1 a 1000. Vazio usa 25.",
    },
    Key {
        name: "REVIEW_CHECKS",
        default: "",
        note: "",
        label: "Suíte antes do Review",
        comment: "REVIEW_CHECKS: Comandos rodados pelo nick antes do Review, sem IA, separados por ';' (ex: cargo test; npm run lint).
Sem shell: cada comando é o programa e os argumentos separados por espaço. Vazio desliga.",
    },
    Key {
        name: "REVIEW_CHECKS_TIMEOUT",
        default: "",
        note: "vazio usa o padrão 30: a suíte é interrompida e marcada como travada depois de 30 \
               minutos.",
        label: "Prazo da suíte",
        comment: "REVIEW_CHECKS_TIMEOUT: Prazo da suíte inteira, em minutos inteiros, pelo menos 1. Vazio usa 30.",
    },
    Key {
        name: "REVIEW_CHECKS_VENV_ENABLED",
        default: "true",
        note: "a suíte usa a .venv/ ou a venv/ da raiz do projeto. Use \"false\" para rodar sem ela.",
        label: "Usar a venv do projeto na suíte",
        comment: r#"REVIEW_CHECKS_VENV_ENABLED: "true" roda a suíte com a .venv/ (ou, sem ela, a venv/) da raiz do projeto.
Só "false" desliga."#,
    },
    Key {
        name: "REVIEW_CHECKS_SIGNALS",
        default: "",
        note: "",
        label: "Sinais de falha da suíte",
        comment: "REVIEW_CHECKS_SIGNALS: Textos que marcam uma falha na saída da suíte, separados por ; e somados aos padrões do nick.
Maiúsculas e minúsculas contam. Exemplo: ERR_;Falhou. Vazio usa só os padrões.",
    },
    Key {
        name: "CONTEXT_LIMIT",
        default: "",
        note: "vazio usa o padrão 100000: acima disso o nick sugere um Desenvolvimento novo ao \
               devolver. 0 desliga a sugestão.",
        label: "Contexto grande",
        comment: "CONTEXT_LIMIT: Tamanho do contexto do agente de Desenvolvimento, em tokens inteiros. Só vale ao devolver a ele
(tecla b) a suíte que falhou ou o resultado do Review: acima dele, o nick sugere abrir um Desenvolvimento
novo. Vazio usa 100000; 0 desliga a sugestão.",
    },
    Key {
        name: crate::stage_models::MODELS_KEY,
        default: "",
        note: "",
        label: "Modelos por etapa",
        comment: "STAGE_MODELS: Modelo por etapa e motor. Exemplo: review:codex=gpt-6.3-astra.
Use etapa:motor=valor, separado por ; (po, tech_leader, development, review e claude ou codex).",
    },
    Key {
        name: crate::stage_models::EFFORTS_KEY,
        default: "",
        note: "",
        label: "Esforços por etapa",
        comment: "STAGE_EFFORTS: Esforço por etapa e motor. Níveis: low, medium, high, xhigh, max e, só no Codex, minimal e ultra.
Use etapa:motor=valor, separado por ; (po, tech_leader, development, review e claude ou codex).",
    },
];

/// Whether `name` is a toggle ("true"/"false") key: its name ends in _ENABLED. The only place
/// with that rule (config_is_toggle_key in bash).
pub fn is_toggle(name: &str) -> bool {
    name.ends_with("_ENABLED")
}

/// The config file in the cwd of the project (CONFIG_CWD_FILE_NAME in bash).
pub const CWD_FILE_NAME: &str = ".nick/nick.conf";
/// The config file of before the ticket 24, never read (CONFIG_CWD_LEGACY_FILE_NAME).
pub const CWD_LEGACY_FILE_NAME: &str = ".nick.conf";

/// What `load` read from a config file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    /// Each key that got a value (an accepted line), in the order of the registry, with the
    /// value of its last accepted line, as raw bytes.
    pub values: Vec<(&'static str, Vec<u8>)>,
    /// The warnings, exactly as bash wrote them on stderr (format, invalid value, missing keys).
    pub warnings: Vec<u8>,
}

/// Reads the bytes of a config file (`path` only names it in the warnings) as config_load of
/// lib/config/config.sh did, without source, eval nor any expansion: the file may be edited by
/// another team, so it must never run code. Pure: the caller reads the file and writes the
/// warnings. The algorithm is the one of bash, literally:
/// - the lines are the ones `while IFS= read -r line || [ -n "$line" ]` sees: split at \n, the
///   NUL bytes dropped, and the last piece read only when something is left of it;
/// - each line is trimmed of the spaces at both ends ([[:space:]], which also takes the \r of
///   CRLF);
/// - for each key, in the order of the registry: `KEY="value"` with no `"` inside the value is
///   accepted (the last accepted line wins) and ends the line, with the invalid-value warning
///   for a toggle key whose value is not "true", "false" nor ""; `KEY=` in any other shape gets
///   the format warning and the line goes on to the next keys (bash has no `continue 2` there);
///   the near forms (`export KEY=`, `export KEY<space>`, `KEY<space>...=`) get the format warning
///   and end the line. Anything else is ignored in silence;
/// - a key never seen (no accepted line, no malformed one) goes into the missing-key warning,
///   after the loop.
///
/// The character classes are those of bash under a UTF-8 locale (glibc's C.UTF-8 and
/// pt_BR.UTF-8 have the same ones), with its fallback: a line that is not valid multibyte text
/// is matched byte by byte, where only ASCII spaces and controls count.
pub fn load(path: &[u8], bytes: &[u8]) -> Loaded {
    scan_keys(NICK_KEYS, path, bytes).0
}

/// The lines of one key in a config file (`locate`): the index (from 0, in the lines split at
/// `\n`) of its last accepted line, the one whose value counts, and of its last malformed line,
/// the one with the format warning.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyLines {
    pub valid: Option<usize>,
    pub malformed: Option<usize>,
}

/// Where the keys are in a config file (NS-82): the lines of each key, in the order of
/// `NICK_KEYS`, and the missing keys (never seen: no accepted line and no malformed one), in the
/// order of the registry, the keys of the missing-key warning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub lines: Vec<KeyLines>,
    pub missing: Vec<&'static str>,
}

/// The `Layout` of the bytes of a config file, by the same code that `load` matches a line with a
/// key (`scan`), so both always agree.
pub fn locate(bytes: &[u8]) -> Layout {
    scan_keys(NICK_KEYS, b"", bytes).1
}

/// The reading of `load` (see it), which also gives where each key is (`locate`).
pub(crate) fn scan_keys(keys: &[Key], path: &[u8], bytes: &[u8]) -> (Loaded, Layout) {
    let mut values: Vec<Option<Vec<u8>>> = vec![None; keys.len()];
    let mut lines = vec![KeyLines::default(); keys.len()];
    let mut warnings = Vec::new();
    for (index, raw) in read_lines(bytes).iter().enumerate() {
        let location = [path, b":", (index + 1).to_string().as_bytes()].concat();
        let text = Text::new(raw);
        let line = text.trim(raw);
        'keys: for (i, key) in keys.iter().enumerate() {
            let name = key.name.as_bytes();
            if let Some(rest) = line.strip_prefix(name).and_then(|r| r.strip_prefix(b"=")) {
                if let Some(value) = quoted(rest) {
                    if is_toggle(key.name) && !matches!(value, b"true" | b"false" | b"") {
                        warn_invalid_toggle(&mut warnings, &location, key, &text.sanitize(value));
                    }
                    values[i] = Some(value.to_vec());
                    lines[i].valid = Some(index);
                    break 'keys;
                }
                lines[i].malformed = Some(index);
                warn_malformed_line(&mut warnings, &location, key.name);
            } else if text.near_form(line, name) {
                lines[i].malformed = Some(index);
                warn_malformed_line(&mut warnings, &location, key.name);
                break 'keys;
            }
        }
    }
    let missing: Vec<&Key> = keys
        .iter()
        .zip(&lines)
        .filter(|(_, lines)| lines.valid.is_none() && lines.malformed.is_none())
        .map(|(key, _)| key)
        .collect();
    if !missing.is_empty() {
        warn_missing_keys(&mut warnings, path, &missing);
    }
    let layout = Layout {
        missing: missing.iter().map(|key| key.name).collect(),
        lines,
    };
    let loaded = Loaded {
        values: keys
            .iter()
            .zip(values)
            .filter_map(|(key, value)| Some((key.name, value?)))
            .collect(),
        warnings,
    };
    (loaded, layout)
}

/// The edition of a config file by lines (NS-82, A4: what the form saves in an existing nick.conf).
/// For each `(KEY, value)` of `changes` (the fields the operator changed), the line that counts of
/// the key (its last accepted line; without one, its last malformed line) becomes `KEY="<value>"`,
/// keeping the `\r` of a CRLF line; a key with no line changes nothing here. With `add_missing`,
/// each missing key (`locate`) is appended at the end, in the order of the registry, as in the
/// skeleton: its comment and `KEY="<value>"` (the value of `changes`, or the default), with a `\n`
/// before when the file doesn't end in one. Every other byte stays as it is: comments, unknown
/// lines, the duplicates that don't count, the NUL bytes. No change and nothing to add gives the
/// same bytes.
pub fn update(bytes: &[u8], changes: &[(&str, &str)], add_missing: bool) -> Vec<u8> {
    let layout = locate(bytes);
    let value_of = |name: &str| {
        changes
            .iter()
            .rev()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| *value)
    };
    let mut replaced: Vec<(usize, &Key, &str)> = Vec::new();
    for (key, lines) in NICK_KEYS.iter().zip(&layout.lines) {
        if let (Some(value), Some(line)) = (value_of(key.name), lines.valid.or(lines.malformed)) {
            replaced.push((line, key, value));
        }
    }
    let mut out = Vec::with_capacity(bytes.len());
    for (index, line) in bytes.split(|b| *b == b'\n').enumerate() {
        if index > 0 {
            out.push(b'\n');
        }
        match replaced.iter().find(|(at, _, _)| *at == index) {
            Some((_, key, value)) => {
                out.extend_from_slice(format!("{}=\"{value}\"", key.name).as_bytes());
                if line.ends_with(b"\r") {
                    out.push(b'\r');
                }
            }
            None => out.extend_from_slice(line),
        }
    }
    if add_missing && !layout.missing.is_empty() {
        if !out.is_empty() && !out.ends_with(b"\n") {
            out.push(b'\n');
        }
        for key in NICK_KEYS
            .iter()
            .filter(|key| layout.missing.contains(&key.name))
        {
            let value = value_of(key.name).unwrap_or(key.default);
            out.extend_from_slice(key_block(key, value).as_bytes());
        }
    }
    out
}

/// The lines of `bytes` as `read -r` gives them (see `load`).
fn read_lines(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut lines: Vec<Vec<u8>> = bytes
        .split(|b| *b == b'\n')
        .map(|line| line.iter().copied().filter(|b| *b != 0).collect())
        .collect();
    // The piece after the last \n (all of it without one) counts only when something is left.
    if lines.last().is_some_and(Vec::is_empty) {
        lines.pop();
    }
    lines
}

/// The value of `"value"` with no `"` inside (bash: `\"*\"`, then `*\"*` refused).
fn quoted(rest: &[u8]) -> Option<&[u8]> {
    let inner = rest.strip_prefix(b"\"")?.strip_suffix(b"\"")?;
    (!inner.contains(&b'"')).then_some(inner)
}

/// A line of the config with the way bash matches it: by characters when it is valid multibyte
/// text, byte by byte otherwise.
struct Text {
    multibyte: bool,
}

impl Text {
    fn new(line: &[u8]) -> Text {
        Text {
            multibyte: decode(line).is_some(),
        }
    }

    /// The character (or byte) at the start of `bytes`: its length and its code point.
    fn first(&self, bytes: &[u8]) -> Option<(usize, u32)> {
        if self.multibyte {
            decode_one(bytes)
        } else {
            bytes.first().map(|b| (1, u32::from(*b)))
        }
    }

    fn is_space(&self, code: u32) -> bool {
        if self.multibyte {
            is_utf8_space(code)
        } else {
            matches!(code, 0x09..=0x0d | 0x20)
        }
    }

    fn is_cntrl(&self, code: u32) -> bool {
        if self.multibyte {
            is_utf8_cntrl(code)
        } else {
            matches!(code, 0x00..=0x1f | 0x7f)
        }
    }

    /// The units (characters or bytes) of `bytes`: (start, end, code point).
    fn units(&self, bytes: &[u8]) -> Vec<(usize, usize, u32)> {
        let mut units = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            let (len, code) = self
                .first(&bytes[at..])
                .unwrap_or((1, u32::from(bytes[at])));
            units.push((at, at + len, code));
            at += len;
        }
        units
    }

    /// `line` without the spaces at both ends.
    fn trim<'a>(&self, line: &'a [u8]) -> &'a [u8] {
        let units = self.units(line);
        let start = units
            .iter()
            .find(|(_, _, code)| !self.is_space(*code))
            .map_or(line.len(), |(start, _, _)| *start);
        let end = units
            .iter()
            .rev()
            .find(|(_, _, code)| !self.is_space(*code))
            .map_or(start, |(_, end, _)| *end);
        &line[start..end.max(start)]
    }

    /// Whether `rest` starts with a space character.
    fn starts_with_space(&self, rest: &[u8]) -> Option<usize> {
        let (len, code) = self.first(rest)?;
        self.is_space(code).then_some(len)
    }

    /// The near forms of `name` (bash: `"export $key"=* | "export $key"[[:space:]]* |
    /// "$key"[[:space:]]*=*`).
    fn near_form(&self, line: &[u8], name: &[u8]) -> bool {
        if let Some(rest) = line
            .strip_prefix(b"export ")
            .and_then(|r| r.strip_prefix(name))
            && (rest.starts_with(b"=") || self.starts_with_space(rest).is_some())
        {
            return true;
        }
        line.strip_prefix(name)
            .and_then(|rest| Some(&rest[self.starts_with_space(rest)?..]))
            .is_some_and(|after| after.contains(&b'='))
    }

    /// `value` with each control character as `?` (bash: `${value//[[:cntrl:]]/?}`).
    fn sanitize(&self, value: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(value.len());
        for (start, end, code) in self.units(value) {
            if self.is_cntrl(code) {
                out.push(b'?');
            } else {
                out.extend_from_slice(&value[start..end]);
            }
        }
        out
    }
}

/// `value` with each control character as `?`, as `${value//[[:cntrl:]]/?}` of bash did in a UTF-8
/// locale (by characters when `value` is valid UTF-8, by bytes otherwise): the jail's messages
/// (NS-80) use the rule of the config's.
pub(crate) fn sanitize_cntrl(value: &[u8]) -> Vec<u8> {
    Text::new(value).sanitize(value)
}

/// [[:space:]] of glibc in a UTF-8 locale (iswspace).
fn is_utf8_space(code: u32) -> bool {
    matches!(
        code,
        0x09..=0x0d
            | 0x20
            | 0x1680
            | 0x2000..=0x2006
            | 0x2008..=0x200a
            | 0x2028
            | 0x2029
            | 0x205f
            | 0x3000
    )
}

/// [[:cntrl:]] of glibc in a UTF-8 locale (iswcntrl).
fn is_utf8_cntrl(code: u32) -> bool {
    matches!(code, 0x00..=0x1f | 0x7f..=0x9f | 0x2028 | 0x2029)
}

/// One character at the start of `bytes` as glibc's mbrtowc decodes UTF-8: sequences of up to 6
/// bytes (code points up to 0x7FFFFFFF), never an overlong form nor a surrogate. Its length and
/// code point, or None when the bytes are not a character.
pub(crate) fn decode_one(bytes: &[u8]) -> Option<(usize, u32)> {
    let lead = *bytes.first()?;
    let (len, initial, min) = match lead {
        0x00..=0x7f => return Some((1, u32::from(lead))),
        0xc2..=0xdf => (2, u32::from(lead & 0x1f), 0x80),
        0xe0..=0xef => (3, u32::from(lead & 0x0f), 0x800),
        0xf0..=0xf7 => (4, u32::from(lead & 0x07), 0x1_0000),
        0xf8..=0xfb => (5, u32::from(lead & 0x03), 0x20_0000),
        0xfc..=0xfd => (6, u32::from(lead & 0x01), 0x400_0000),
        _ => return None,
    };
    let tail = bytes.get(1..len)?;
    let mut code = initial;
    for byte in tail {
        if byte & 0xc0 != 0x80 {
            return None;
        }
        code = (code << 6) | u32::from(byte & 0x3f);
    }
    if code < min || (0xd800..=0xdfff).contains(&code) {
        return None;
    }
    Some((len, code))
}

/// The code points of `bytes`, or None when they are not valid multibyte text for glibc.
fn decode(bytes: &[u8]) -> Option<Vec<u32>> {
    let mut codes = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let (len, code) = decode_one(&bytes[at..])?;
        codes.push(code);
        at += len;
    }
    Some(codes)
}

/// The format warning (config_warn_malformed_line).
fn warn_malformed_line(out: &mut Vec<u8>, location: &[u8], key: &str) {
    out.extend_from_slice(b"Aviso: ");
    out.extend_from_slice(location);
    out.extend_from_slice(
        format!(
            ": linha de {key} ignorada (formato esperado: {key}=\"valor\", sem aspas duplas \
             dentro do valor)\n"
        )
        .as_bytes(),
    );
}

/// The invalid-value warning (config_warn_invalid_toggle), with `value` already sanitized. It
/// ends with the note of the key, or with "a opção está desligada." when it has none.
fn warn_invalid_toggle(out: &mut Vec<u8>, location: &[u8], key: &Key, value: &[u8]) {
    let end = if key.note.is_empty() {
        "a opção está desligada."
    } else {
        key.note
    };
    out.extend_from_slice(b"Aviso: ");
    out.extend_from_slice(location);
    out.extend_from_slice(b": valor \"");
    out.extend_from_slice(value);
    out.extend_from_slice(
        format!(
            "\" inválido para {} (valores aceitos: \"true\", \"false\" ou \"\") — {end}\n",
            key.name
        )
        .as_bytes(),
    );
}

/// The missing-key warning (config_warn_missing_keys): one block, only its first line starts
/// with "Aviso:", each key with the line to add and its note on a comment line before it.
fn warn_missing_keys(out: &mut Vec<u8>, path: &[u8], missing: &[&Key]) {
    out.extend_from_slice(b"Aviso: ");
    out.extend_from_slice(path);
    out.extend_from_slice(
        " não tem todas as chaves da configuração — cada chave ausente funciona como o valor \
         sugerido abaixo. Adicione ao arquivo:\n"
            .as_bytes(),
    );
    for key in missing {
        if !key.note.is_empty() {
            out.extend_from_slice(format!("  # {}: {}\n", key.name, key.note).as_bytes());
        }
        out.extend_from_slice(format!("  {}=\"{}\"\n", key.name, key.default).as_bytes());
    }
}

/// What `legacy_check` found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Legacy {
    /// No old file: nothing to say.
    Silent,
    /// Both files: the new one wins, with this warning (exit 0).
    Warning(Vec<u8>),
    /// Only the old file: this error, with the mv that migrates it (exit 1).
    Error(Vec<u8>),
}

/// The check of the old config file in `dir` (`dir/.nick.conf`, never read), as
/// config_cwd_legacy_check of lib/config/config.sh: `dir` is the $PWD of bash, used as it comes
/// (the logical path), and `exists` tells whether a path exists (`[ -e ]`). Pure: the caller
/// writes the message.
pub fn legacy_check(dir: &OsStr, exists: impl Fn(&Path) -> bool) -> Legacy {
    let join = |name: &str| [dir.as_bytes(), b"/", name.as_bytes()].concat();
    let legacy = join(CWD_LEGACY_FILE_NAME);
    let current = join(CWD_FILE_NAME);
    if !exists(Path::new(OsStr::from_bytes(&legacy))) {
        return Legacy::Silent;
    }
    if exists(Path::new(OsStr::from_bytes(&current))) {
        return Legacy::Warning(
            [
                b"Aviso: ".as_slice(),
                &legacy,
                " não é mais lido — a configuração vem de ".as_bytes(),
                &current,
                b". Apague o arquivo antigo.\n",
            ]
            .concat(),
        );
    }
    let nick_dir = CWD_FILE_NAME.rsplit_once('/').map_or(".", |(dir, _)| dir);
    Legacy::Error(
        [
            format!("Erro: a configuração do projeto agora fica em {CWD_FILE_NAME}, e ").as_bytes(),
            &legacy,
            format!(
                " não é mais lido.\nMova o arquivo e rode de novo (na raiz do projeto):\n  \
                 mkdir -p {nick_dir} && mv {CWD_LEGACY_FILE_NAME} {CWD_FILE_NAME}\nDepois, \
                 versione {CWD_FILE_NAME} e o {nick_dir}/.gitignore que o nick cria na próxima \
                 execução.\n"
            )
            .as_bytes(),
        ]
        .concat(),
    )
}

/// The skeleton of the config (the `config_print_skeleton nick` of the old lib/config/config.sh,
/// NS-82): three header lines, then, for each key in the order of the registry, each line of its
/// comment as `# <line>` (a blank one as `#`, with no space) and `KEY="<value>"`. The value is the
/// one given in `values` (by name; the last one wins) or the default, literally: no expansion and
/// no escape (checking it is `answer`'s job). LF, ending in `\n`, with no space at the end of a
/// line: the text hooks of the target team (pre-commit) find nothing to fix.
pub fn skeleton(values: &[(&str, &str)]) -> String {
    let mut out = String::from(
        "# Config do projeto pro nick. Preencha as variáveis abaixo e salve.\n\
         # Não é executado: o nick lê só linhas CHAVE=\"valor\" (aspas duplas, sem aspas dentro \
         do valor nem comentário no fim da linha) das chaves abaixo.\n\
         # Mantenha todas as chaves abaixo, mesmo as que não usar (o nick avisa quando falta \
         alguma). Nas chaves *_ENABLED, use só \"true\", \"false\" ou \"\".\n",
    );
    for key in NICK_KEYS {
        let value = values
            .iter()
            .rev()
            .find(|(name, _)| *name == key.name)
            .map_or(key.default, |(_, value)| value);
        out.push_str(&key_block(key, value));
    }
    out
}

/// The block of a key in the skeleton: its comment (`# ` before each line, a blank one as `#`)
/// and `KEY="<value>"`, each line with its `\n`. Also what `update` appends for a missing key.
fn key_block(key: &Key, value: &str) -> String {
    let mut out = String::new();
    for line in key.comment.split('\n') {
        if line.is_empty() {
            out.push_str("#\n");
        } else {
            out.push_str(&format!("# {line}\n"));
        }
    }
    out.push_str(&format!("{}=\"{value}\"\n", key.name));
    out
}

/// The refusal of an answer of the form (the text of the old `config_init`, which never echoes
/// the value).
pub const ANSWER_REFUSAL: &str = "Erro: a resposta não pode ter aspas duplas (\") nem caracteres \
                                  de controle. Tente de novo.";

/// An answer of a text field of the form (NS-82, D4: the rule of the old `config_init`): trimmed
/// at both ends of space, tab and `\n` only (the default IFS of `read`), then refused when it has
/// a `"` (the reader takes no quote inside a value) or a control character of the [[:cntrl:]] of
/// a UTF-8 locale (`is_utf8_cntrl`, as decided in the NS-77, whatever the locale). An accent is
/// accepted.
pub fn answer(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim_matches([' ', '\t', '\n']);
    if trimmed
        .chars()
        .any(|c| c == '"' || is_utf8_cntrl(u32::from(c)))
    {
        return Err(ANSWER_REFUSAL);
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The keys, in the order of the skeleton and of the missing-key warning (the order of the
    /// old lib/config/keys.sh and of its bridge output, until the NS-82).
    #[test]
    fn the_registry_has_its_keys_in_the_order_of_keys_sh() {
        let names: Vec<&str> = NICK_KEYS.iter().map(|key| key.name).collect();
        assert_eq!(
            names,
            [
                "STACK_DESCRIPTION",
                "SENTRY_ENABLED",
                "PERMISSION_ENABLED",
                "JIRA_ENABLED",
                "JIRA_URL",
                "PRODUCTION_ENABLED",
                "TDD_ENABLED",
                "JAIL_ENABLED",
                "JAIL_CLIPBOARD",
                "JAIL_FORWARD_PORTS",
                "JAIL_ALLOW_HOSTS",
                "ALERT_FACTOR",
                "ALERT_MIN_TICKETS",
                "INSTRUCTIONS_CLEANUP_DAYS",
                "INSTRUCTIONS_CLEANUP_GROWTH",
                "REVIEW_CHECKS",
                "REVIEW_CHECKS_TIMEOUT",
                "REVIEW_CHECKS_VENV_ENABLED",
                "REVIEW_CHECKS_SIGNALS",
                "CONTEXT_LIMIT",
                "STAGE_MODELS",
                "STAGE_EFFORTS",
            ]
        );
    }

    /// "true" only in TDD_ENABLED and REVIEW_CHECKS_VENV_ENABLED (NS-109), "false" in the other
    /// toggles, "" in the text keys.
    #[test]
    fn the_defaults_follow_the_toggle_rule() {
        for key in NICK_KEYS {
            let expected = match key.name {
                "TDD_ENABLED" | "REVIEW_CHECKS_VENV_ENABLED" => "true",
                name if is_toggle(name) => "false",
                _ => "",
            };
            assert_eq!(key.default, expected, "{}", key.name);
        }
        let toggles: Vec<&str> = NICK_KEYS
            .iter()
            .filter(|key| is_toggle(key.name))
            .map(|key| key.name)
            .collect();
        assert_eq!(
            toggles,
            [
                "SENTRY_ENABLED",
                "PERMISSION_ENABLED",
                "JIRA_ENABLED",
                "PRODUCTION_ENABLED",
                "TDD_ENABLED",
                "JAIL_ENABLED",
                "REVIEW_CHECKS_VENV_ENABLED",
            ]
        );
    }

    /// The toggle rule is the suffix _ENABLED, and only it (config_is_toggle_key).
    #[test]
    fn a_toggle_key_ends_in_enabled() {
        for name in ["FAKE_ENABLED", "FAKE_ON_ENABLED", "X_ENABLED"] {
            assert!(is_toggle(name), "{name}");
        }
        for name in ["FAKE_TEXT", "FAKE_ENABLED_OLD", "FAKE_ENABLE", "ENABLED"] {
            assert!(!is_toggle(name), "{name}");
        }
    }

    /// The nine notes, literally; the other keys have none.
    #[test]
    fn only_the_keys_whose_absence_may_mislead_have_a_note() {
        for key in NICK_KEYS {
            let expected = match key.name {
                "PRODUCTION_ENABLED" => {
                    "a pergunta de impacto em produção está desligada no prompt do PO. Use \
                     \"true\" para ligá-la ou \"false\" para mantê-la desligada."
                }
                "TDD_ENABLED" => {
                    "a metodologia TDD continua ligada nos prompts de Tech Leader, \
                     Desenvolvimento e Review. Use \"false\" só em projeto sem testes \
                     automatizados."
                }
                "ALERT_FACTOR" => {
                    "vazio usa o padrão 2: alerta quando o ticket passa de 2× a mediana do \
                     histórico."
                }
                "ALERT_MIN_TICKETS" => {
                    "vazio usa o padrão 8: só alerta com pelo menos 8 tickets concluídos no \
                     histórico."
                }
                "INSTRUCTIONS_CLEANUP_DAYS" => {
                    "vazio usa o padrão 90: a limpeza das instruções fica pendente 90 dias \
                     depois da última."
                }
                "INSTRUCTIONS_CLEANUP_GROWTH" => {
                    "vazio usa o padrão 25: a limpeza das instruções fica pendente quando elas \
                     crescem 25% desde a última."
                }
                "REVIEW_CHECKS_TIMEOUT" => {
                    "vazio usa o padrão 30: a suíte é interrompida e marcada como travada \
                     depois de 30 minutos."
                }
                "REVIEW_CHECKS_VENV_ENABLED" => {
                    "a suíte usa a .venv/ ou a venv/ da raiz do projeto. Use \"false\" para rodar sem \
                     ela."
                }
                "CONTEXT_LIMIT" => {
                    "vazio usa o padrão 100000: acima disso o nick sugere um Desenvolvimento \
                     novo ao devolver. 0 desliga a sugestão."
                }
                _ => "",
            };
            assert_eq!(key.note, expected, "{}", key.name);
        }
    }

    /// NS-82 (D6): every comment is not empty and no line of it ends in a space, a tab or a CR,
    /// so the skeleton stays clean for the text hooks of the target team (trailing-whitespace,
    /// mixed-line-ending); the rule of config_register_key, now on the registry.
    #[test]
    fn every_comment_is_not_empty_and_has_no_trailing_space() {
        for key in NICK_KEYS {
            assert!(!key.comment.is_empty(), "{}", key.name);
            for line in key.comment.split('\n') {
                assert!(!line.ends_with([' ', '\t', '\r']), "{}: {line:?}", key.name);
            }
            // The comment names its key first, as every comment of the skeleton did.
            assert!(
                key.comment.starts_with(&format!("{}: ", key.name)),
                "{}",
                key.name
            );
        }
    }

    /// NS-82 (D6: "a toggle key has no init question" became "every key has a label"): the
    /// labels of the form, literally, in the order of the registry.
    #[test]
    fn every_key_has_the_label_of_the_plan() {
        let labels: Vec<(&str, &str)> = NICK_KEYS.iter().map(|k| (k.name, k.label)).collect();
        assert_eq!(
            labels,
            [
                ("STACK_DESCRIPTION", "Stack técnica"),
                ("SENTRY_ENABLED", "Usa Sentry"),
                ("PERMISSION_ENABLED", "Tem sistema de permissões"),
                ("JIRA_ENABLED", "Tem o MCP do Jira"),
                ("JIRA_URL", "URL base dos links do Jira"),
                ("PRODUCTION_ENABLED", "Está em produção"),
                ("TDD_ENABLED", "Metodologia TDD"),
                ("JAIL_ENABLED", "Rodar o agente na jail (ai-jail)"),
                (
                    "JAIL_CLIPBOARD",
                    "Clipboard na jail (restrito, medio ou brando)"
                ),
                ("JAIL_FORWARD_PORTS", "Portas liberadas na jail"),
                ("JAIL_ALLOW_HOSTS", "Hosts liberados na jail"),
                ("ALERT_FACTOR", "Fator de alerta"),
                ("ALERT_MIN_TICKETS", "Histórico mínimo"),
                ("INSTRUCTIONS_CLEANUP_DAYS", "Dias entre limpezas"),
                ("INSTRUCTIONS_CLEANUP_GROWTH", "Crescimento para limpar (%)"),
                ("REVIEW_CHECKS", "Suíte antes do Review"),
                ("REVIEW_CHECKS_TIMEOUT", "Prazo da suíte"),
                (
                    "REVIEW_CHECKS_VENV_ENABLED",
                    "Usar a venv do projeto na suíte"
                ),
                ("REVIEW_CHECKS_SIGNALS", "Sinais de falha da suíte"),
                ("CONTEXT_LIMIT", "Contexto grande"),
                ("STAGE_MODELS", "Modelos por etapa"),
                ("STAGE_EFFORTS", "Esforços por etapa"),
            ]
        );
        for key in NICK_KEYS {
            assert_eq!(key.label.trim(), key.label, "{}", key.name);
            assert!(!key.label.is_empty(), "{}", key.name);
        }
    }

    /// Every name in ^[A-Z][A-Z0-9_]*$ (the rule of config_register_key), without repeats.
    #[test]
    fn every_name_is_uppercase_and_unique() {
        for (i, key) in NICK_KEYS.iter().enumerate() {
            let bytes = key.name.as_bytes();
            assert!(bytes[0].is_ascii_uppercase(), "{}", key.name);
            assert!(
                bytes
                    .iter()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || *b == b'_'),
                "{}",
                key.name
            );
            assert!(
                NICK_KEYS[..i].iter().all(|other| other.name != key.name),
                "{} repeated",
                key.name
            );
        }
    }
}

/// The reader and its warnings, ported from lib/tests/test_config.sh (with the fake keys
/// translated to a real key of the same nature: FAKE_TEXT → STACK_DESCRIPTION, FAKE_ENABLED →
/// SENTRY_ENABLED, FAKE_NOTE_ENABLED → PRODUCTION_ENABLED, FAKE_ON_ENABLED → TDD_ENABLED) and from
/// lib/tests/test_keys.sh, with the expected texts literal.
#[cfg(test)]
mod reader_tests {
    use super::*;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    const FILE: &str = "/proj/.nick/nick.conf";
    const OFF: &str = "a opção está desligada.";
    const PRODUCTION_NOTE: &str = "a pergunta de impacto em produção está desligada no prompt \
        do PO. Use \"true\" para ligá-la ou \"false\" para mantê-la desligada.";
    const TDD_NOTE: &str = "a metodologia TDD continua ligada nos prompts de Tech Leader, \
        Desenvolvimento e Review. Use \"false\" só em projeto sem testes automatizados.";
    const FACTOR_NOTE: &str =
        "vazio usa o padrão 2: alerta quando o ticket passa de 2× a mediana do histórico.";
    const MINIMUM_NOTE: &str =
        "vazio usa o padrão 8: só alerta com pelo menos 8 tickets concluídos no histórico.";
    const DAYS_NOTE: &str =
        "vazio usa o padrão 90: a limpeza das instruções fica pendente 90 dias depois da última.";
    const GROWTH_NOTE: &str = "vazio usa o padrão 25: a limpeza das instruções fica pendente \
                               quando elas crescem 25% desde a última.";
    const CHECKS_NOTE: &str = "vazio usa o padrão 30: a suíte é interrompida e marcada como \
                               travada depois de 30 minutos.";
    const CONTEXT_NOTE: &str = "vazio usa o padrão 100000: acima disso o nick sugere um \
                                Desenvolvimento novo ao devolver. 0 desliga a sugestão.";
    const VENV_NOTE: &str = "a suíte usa a .venv/ ou a venv/ da raiz do projeto. Use \"false\" \
                             para rodar sem ela.";

    /// A line KEY="" for each key but `except`: a complete fixture, with no missing key.
    fn blank_except(except: &[&str]) -> Vec<String> {
        NICK_KEYS
            .iter()
            .filter(|key| !except.contains(&key.name))
            .map(|key| format!("{}=\"\"", key.name))
            .collect()
    }

    /// `lines` joined, each with its \n.
    fn text(lines: &[String]) -> Vec<u8> {
        lines
            .iter()
            .flat_map(|l| format!("{l}\n").into_bytes())
            .collect()
    }

    /// A complete fixture with `extra` lines after the blank ones of the other keys.
    fn with(except: &[&str], extra: &[&str]) -> Vec<u8> {
        let mut lines = blank_except(except);
        lines.extend(extra.iter().map(|l| l.to_string()));
        text(&lines)
    }

    /// The result of `load` on FILE as text: (key, value) pairs and the warnings.
    fn run(bytes: &[u8]) -> (Vec<(String, Vec<u8>)>, String) {
        let loaded = load(FILE.as_bytes(), bytes);
        let values = loaded
            .values
            .iter()
            .map(|(key, value)| (key.to_string(), value.clone()))
            .collect();
        (values, String::from_utf8(loaded.warnings).expect("UTF-8"))
    }

    /// The value `key` got, if any.
    fn value_of(bytes: &[u8], key: &str) -> Option<Vec<u8>> {
        run(bytes)
            .0
            .into_iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }

    fn malformed(line: usize, key: &str) -> String {
        format!(
            "Aviso: {FILE}:{line}: linha de {key} ignorada (formato esperado: {key}=\"valor\", \
             sem aspas duplas dentro do valor)\n"
        )
    }

    fn invalid(line: usize, key: &str, value: &str, end: &str) -> String {
        format!(
            "Aviso: {FILE}:{line}: valor \"{value}\" inválido para {key} (valores aceitos: \
             \"true\", \"false\" ou \"\") — {end}\n"
        )
    }

    fn missing(lines: &[&str]) -> String {
        let mut out = format!(
            "Aviso: {FILE} não tem todas as chaves da configuração — cada chave ausente funciona \
             como o valor sugerido abaixo. Adicione ao arquivo:\n"
        );
        for line in lines {
            out.push_str(&format!("  {line}\n"));
        }
        out
    }

    fn production_note_line() -> String {
        format!("# PRODUCTION_ENABLED: {PRODUCTION_NOTE}")
    }

    fn tdd_note_line() -> String {
        format!("# TDD_ENABLED: {TDD_NOTE}")
    }

    /// Every line the missing-key warning suggests for a file without any key.
    fn all_missing() -> Vec<String> {
        vec![
            "STACK_DESCRIPTION=\"\"".into(),
            "SENTRY_ENABLED=\"false\"".into(),
            "PERMISSION_ENABLED=\"false\"".into(),
            "JIRA_ENABLED=\"false\"".into(),
            "JIRA_URL=\"\"".into(),
            production_note_line(),
            "PRODUCTION_ENABLED=\"false\"".into(),
            tdd_note_line(),
            "TDD_ENABLED=\"true\"".into(),
            "JAIL_ENABLED=\"false\"".into(),
            "JAIL_CLIPBOARD=\"\"".into(),
            "JAIL_FORWARD_PORTS=\"\"".into(),
            "JAIL_ALLOW_HOSTS=\"\"".into(),
            format!("# ALERT_FACTOR: {FACTOR_NOTE}"),
            "ALERT_FACTOR=\"\"".into(),
            format!("# ALERT_MIN_TICKETS: {MINIMUM_NOTE}"),
            "ALERT_MIN_TICKETS=\"\"".into(),
            format!("# INSTRUCTIONS_CLEANUP_DAYS: {DAYS_NOTE}"),
            "INSTRUCTIONS_CLEANUP_DAYS=\"\"".into(),
            format!("# INSTRUCTIONS_CLEANUP_GROWTH: {GROWTH_NOTE}"),
            "INSTRUCTIONS_CLEANUP_GROWTH=\"\"".into(),
            "REVIEW_CHECKS=\"\"".into(),
            format!("# REVIEW_CHECKS_TIMEOUT: {CHECKS_NOTE}"),
            "REVIEW_CHECKS_TIMEOUT=\"\"".into(),
            format!("# REVIEW_CHECKS_VENV_ENABLED: {VENV_NOTE}"),
            "REVIEW_CHECKS_VENV_ENABLED=\"true\"".into(),
            "REVIEW_CHECKS_SIGNALS=\"\"".into(),
            format!("# CONTEXT_LIMIT: {CONTEXT_NOTE}"),
            "CONTEXT_LIMIT=\"\"".into(),
            "STAGE_MODELS=\"\"".into(),
            "STAGE_EFFORTS=\"\"".into(),
        ]
    }

    fn pairs(pairs: &[(&str, &str)]) -> Vec<(String, Vec<u8>)> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.as_bytes().to_vec()))
            .collect()
    }

    // ---- grammar: only KEY="value" of the registered keys, nothing executed ----

    #[test]
    fn a_complete_file_gives_every_value_in_the_order_of_the_registry() {
        let mut lines = blank_except(&[
            "STACK_DESCRIPTION",
            "SENTRY_ENABLED",
            "PRODUCTION_ENABLED",
            "TDD_ENABLED",
        ]);
        lines.splice(
            0..0,
            [
                "# comentário".to_string(),
                "TDD_ENABLED=\"\"".into(),
                "STACK_DESCRIPTION=\"texto (com [ ], vírgula)\"".into(),
                "".into(),
                "SENTRY_ENABLED=\"true\"".into(),
                "PRODUCTION_ENABLED=\"false\"".into(),
            ],
        );
        let (values, warnings) = run(&text(&lines));
        assert_eq!(warnings, "");
        assert_eq!(values.len(), 22, "every key, once");
        let names: Vec<&str> = values.iter().map(|(k, _)| k.as_str()).collect();
        let registry: Vec<&str> = NICK_KEYS.iter().map(|k| k.name).collect();
        assert_eq!(names, registry, "in the order of the registry");
        assert_eq!(values[0].1, "texto (com [ ], vírgula)".as_bytes());
        assert_eq!(values[1].1, b"true");
        assert_eq!(values[5].1, b"false");
        assert_eq!(values[6].1, b"");
    }

    #[test]
    fn dollar_command_substitution_and_backticks_stay_literal() {
        let line = "STACK_DESCRIPTION=\"$HOME $(touch /x/m) `touch /x/b` \\n\"";
        assert_eq!(
            value_of(&with(&["STACK_DESCRIPTION"], &[line]), "STACK_DESCRIPTION"),
            Some(b"$HOME $(touch /x/m) `touch /x/b` \\n".to_vec())
        );
    }

    #[test]
    fn command_lines_are_ignored_in_silence() {
        let (values, warnings) = run(&with(&[], &["echo executou", "touch /x/marker"]));
        assert_eq!(warnings, "");
        assert_eq!(values.len(), 22);
    }

    #[test]
    fn spaces_tabs_and_the_cr_of_crlf_around_the_line_are_trimmed() {
        let mut bytes =
            b"  \tSTACK_DESCRIPTION=\"aparado\" \t\r\nSENTRY_ENABLED=\"true\"\r\n".to_vec();
        for line in blank_except(&["STACK_DESCRIPTION", "SENTRY_ENABLED"]) {
            bytes.extend_from_slice(format!("{line}\r\n").as_bytes());
        }
        let (values, warnings) = run(&bytes);
        assert_eq!(warnings, "");
        assert_eq!(values[0], ("STACK_DESCRIPTION".into(), b"aparado".to_vec()));
        assert_eq!(values[1], ("SENTRY_ENABLED".into(), b"true".to_vec()));
    }

    #[test]
    fn a_quote_inside_the_value_or_a_trailing_comment_is_not_applied() {
        let file = with(&["STACK_DESCRIPTION"], &["STACK_DESCRIPTION=\"a\"b\""]);
        let (values, warnings) = run(&file);
        assert!(!values.iter().any(|(k, _)| k == "STACK_DESCRIPTION"));
        assert_eq!(warnings, malformed(22, "STACK_DESCRIPTION"));
        let file = with(
            &["SENTRY_ENABLED"],
            &["SENTRY_ENABLED=\"true\" # comentário"],
        );
        assert_eq!(value_of(&file, "SENTRY_ENABLED"), None);
    }

    #[test]
    fn the_last_line_without_a_line_break_is_read() {
        let mut file = with(&["TDD_ENABLED"], &[]);
        file.extend_from_slice(b"TDD_ENABLED=\"false\"");
        assert_eq!(value_of(&file, "TDD_ENABLED"), Some(b"false".to_vec()));
        // test_keys.sh: the last line with CRLF and no final \n, without the \r in the value.
        assert_eq!(
            value_of(b"JIRA_ENABLED=\"true\"\r", "JIRA_ENABLED"),
            Some(b"true".to_vec())
        );
    }

    #[test]
    fn unknown_keys_are_ignored_in_silence() {
        let file = with(
            &[],
            &[
                "PATH=\"/x\"",
                "CONFIG_KEYS=\"x\"",
                "OTHER=\"x\"",
                "TYPE=\"review\"",
                "STACK_DESCRIPTION_EXTRA = \"x\"",
                "STACK_DESCRIPTION_EXTRA=\"x\"",
                "stack_description=\"x\"",
            ],
        );
        let (values, warnings) = run(&file);
        assert_eq!(warnings, "");
        assert!(values.iter().all(|(_, v)| v.is_empty()), "{values:?}");
        assert_eq!(values.len(), 22);
    }

    #[test]
    fn an_indented_line_and_an_empty_value_are_accepted() {
        let file = with(&["PERMISSION_ENABLED"], &["  PERMISSION_ENABLED=\"true\""]);
        assert_eq!(
            value_of(&file, "PERMISSION_ENABLED"),
            Some(b"true".to_vec())
        );
        let (values, warnings) = run(&with(&[], &[]));
        assert_eq!(warnings, "");
        assert_eq!(values[0], ("STACK_DESCRIPTION".into(), Vec::new()));
    }

    // ---- the format warning ----

    #[test]
    fn a_line_of_a_key_out_of_the_format_gets_one_warning_and_is_not_applied() {
        for line in [
            "SENTRY_ENABLED=true",
            "export SENTRY_ENABLED=\"true\"",
            "SENTRY_ENABLED = \"true\"",
            "SENTRY_ENABLED =\"true\"",
            "SENTRY_ENABLED=\"true\" && touch /x/marker",
            "SENTRY_ENABLED=TRUE",
            "export SENTRY_ENABLED \"true\"",
        ] {
            let (values, warnings) = run(&with(&["SENTRY_ENABLED"], &[line]));
            assert_eq!(warnings, malformed(22, "SENTRY_ENABLED"), "{line}");
            assert!(!values.iter().any(|(k, _)| k == "SENTRY_ENABLED"), "{line}");
        }
    }

    /// test_keys.sh: the near forms of other keys, with the line number of the file.
    #[test]
    fn near_forms_warn_once_with_the_file_and_the_line() {
        for (line, key) in [
            ("export JIRA_ENABLED=\"true\"", "JIRA_ENABLED"),
            ("SENTRY_ENABLED = \"true\"", "SENTRY_ENABLED"),
            ("PERMISSION_ENABLED =\"true\"", "PERMISSION_ENABLED"),
            ("JIRA_ENABLED=\"true\" && touch /x/m", "JIRA_ENABLED"),
            ("SENTRY_ENABLED=true", "SENTRY_ENABLED"),
        ] {
            let mut lines = vec!["# linha 1".to_string(), line.to_string()];
            lines.extend(blank_except(&[key]));
            let (values, warnings) = run(&text(&lines));
            assert_eq!(warnings, malformed(2, key), "{line}");
            assert!(!values.iter().any(|(k, _)| k == key), "{line}");
        }
    }

    // ---- the invalid-value warning ----

    #[test]
    fn invalid_toggle_values_stay_assigned_with_one_warning_per_line() {
        let file = text(&[
            "STACK_DESCRIPTION=\"sim\"".into(),
            "SENTRY_ENABLED=\"sim\"".into(),
            "PRODUCTION_ENABLED=\"TRUE\"".into(),
            "TDD_ENABLED=\"False\"".into(),
        ]);
        let (values, warnings) = run(&file);
        assert_eq!(
            values,
            pairs(&[
                ("STACK_DESCRIPTION", "sim"),
                ("SENTRY_ENABLED", "sim"),
                ("PRODUCTION_ENABLED", "TRUE"),
                ("TDD_ENABLED", "False"),
            ])
        );
        let mut expected = invalid(2, "SENTRY_ENABLED", "sim", OFF)
            + &invalid(3, "PRODUCTION_ENABLED", "TRUE", PRODUCTION_NOTE)
            + &invalid(4, "TDD_ENABLED", "False", TDD_NOTE);
        expected.push_str(&missing(&[
            "PERMISSION_ENABLED=\"false\"",
            "JIRA_ENABLED=\"false\"",
            "JIRA_URL=\"\"",
            "JAIL_ENABLED=\"false\"",
            "JAIL_CLIPBOARD=\"\"",
            "JAIL_FORWARD_PORTS=\"\"",
            "JAIL_ALLOW_HOSTS=\"\"",
            &format!("# ALERT_FACTOR: {FACTOR_NOTE}"),
            "ALERT_FACTOR=\"\"",
            &format!("# ALERT_MIN_TICKETS: {MINIMUM_NOTE}"),
            "ALERT_MIN_TICKETS=\"\"",
            &format!("# INSTRUCTIONS_CLEANUP_DAYS: {DAYS_NOTE}"),
            "INSTRUCTIONS_CLEANUP_DAYS=\"\"",
            &format!("# INSTRUCTIONS_CLEANUP_GROWTH: {GROWTH_NOTE}"),
            "INSTRUCTIONS_CLEANUP_GROWTH=\"\"",
            "REVIEW_CHECKS=\"\"",
            &format!("# REVIEW_CHECKS_TIMEOUT: {CHECKS_NOTE}"),
            "REVIEW_CHECKS_TIMEOUT=\"\"",
            &format!("# REVIEW_CHECKS_VENV_ENABLED: {VENV_NOTE}"),
            "REVIEW_CHECKS_VENV_ENABLED=\"true\"",
            "REVIEW_CHECKS_SIGNALS=\"\"",
            &format!("# CONTEXT_LIMIT: {CONTEXT_NOTE}"),
            "CONTEXT_LIMIT=\"\"",
            "STAGE_MODELS=\"\"",
            "STAGE_EFFORTS=\"\"",
        ]));
        assert_eq!(warnings, expected);
    }

    #[test]
    fn each_toggle_with_an_invalid_value_gets_the_exact_warning() {
        for key in [
            "SENTRY_ENABLED",
            "PERMISSION_ENABLED",
            "JIRA_ENABLED",
            "PRODUCTION_ENABLED",
            "TDD_ENABLED",
            "JAIL_ENABLED",
            "REVIEW_CHECKS_VENV_ENABLED",
        ] {
            let end = match key {
                "PRODUCTION_ENABLED" => PRODUCTION_NOTE,
                "TDD_ENABLED" => TDD_NOTE,
                "REVIEW_CHECKS_VENV_ENABLED" => VENV_NOTE,
                _ => OFF,
            };
            for value in ["TRUE", "True", "sim"] {
                let line = format!("{key}=\"{value}\"");
                let (values, warnings) = run(&with(&[key], &[&line]));
                assert_eq!(warnings, invalid(22, key, value, end), "{line}");
                assert!(!warnings.contains("Existe impacto em produção?"));
                assert!(!warnings.contains("--init"));
                assert!(values.contains(&(key.to_string(), value.as_bytes().to_vec())));
            }
            for value in ["true", "false", ""] {
                let line = format!("{key}=\"{value}\"");
                let (values, warnings) = run(&with(&[key], &[&line]));
                assert_eq!(warnings, "", "{line}");
                assert!(values.contains(&(key.to_string(), value.as_bytes().to_vec())));
            }
        }
    }

    #[test]
    fn text_keys_are_never_checked() {
        for key in [
            "STACK_DESCRIPTION",
            "JIRA_URL",
            "JAIL_CLIPBOARD",
            "JAIL_FORWARD_PORTS",
            "JAIL_ALLOW_HOSTS",
        ] {
            for value in ["", "TRUE", "sim", "Django, DRF"] {
                let line = format!("{key}=\"{value}\"");
                assert_eq!(run(&with(&[key], &[&line])).1, "", "{line}");
            }
        }
    }

    #[test]
    fn a_line_out_of_the_format_gets_no_value_warning() {
        let (_, warnings) = run(&with(&["JIRA_ENABLED"], &["JIRA_ENABLED=TRUE"]));
        assert_eq!(warnings, malformed(22, "JIRA_ENABLED"));
    }

    #[test]
    fn two_invalid_lines_give_two_warnings_in_the_order_of_the_file() {
        let file = with(
            &[],
            &["SENTRY_ENABLED=\"TRUE\"", "PERMISSION_ENABLED=\"sim\""],
        );
        assert_eq!(
            run(&file).1,
            invalid(23, "SENTRY_ENABLED", "TRUE", OFF)
                + &invalid(24, "PERMISSION_ENABLED", "sim", OFF)
        );
    }

    /// The TDD stays on unless a valid TDD_ENABLED="false" line: the hybrid line is not applied,
    /// and the commented one is not seen.
    #[test]
    fn only_a_valid_false_line_turns_the_tdd_off() {
        let (values, warnings) = run(&with(
            &["TDD_ENABLED"],
            &["TDD_ENABLED=\"false\" && touch /x/tdd"],
        ));
        assert!(!values.iter().any(|(k, _)| k == "TDD_ENABLED"));
        assert_eq!(warnings, malformed(22, "TDD_ENABLED"));
        let (values, warnings) = run(&with(&["TDD_ENABLED"], &["# TDD_ENABLED=\"false\""]));
        assert!(!values.iter().any(|(k, _)| k == "TDD_ENABLED"));
        let tdd = tdd_note_line();
        assert_eq!(warnings, missing(&[&tdd, "TDD_ENABLED=\"true\""]));
        let (_, warnings) = run(&with(&["TDD_ENABLED"], &["TDD_ENABLED=\"sim\""]));
        assert!(!warnings.contains("a opção está desligada"));
        assert!(warnings.contains("continua ligada"));
    }

    // ---- control characters ----

    #[test]
    fn control_characters_become_a_question_mark_only_in_the_warning() {
        let raw = "a\u{1b}[31mb";
        let line = format!("SENTRY_ENABLED=\"{raw}\"");
        let (values, warnings) = run(&with(&["SENTRY_ENABLED"], &[&line]));
        assert_eq!(warnings, invalid(22, "SENTRY_ENABLED", "a?[31mb", OFF));
        assert!(!warnings.contains('\u{1b}'));
        assert!(values.contains(&("SENTRY_ENABLED".into(), raw.as_bytes().to_vec())));
    }

    #[test]
    fn an_accented_value_is_intact_in_the_warning() {
        let (_, warnings) = run(&with(&["JIRA_ENABLED"], &["JIRA_ENABLED=\"não\""]));
        assert_eq!(warnings, invalid(22, "JIRA_ENABLED", "não", OFF));
    }

    // ---- the missing-key warning ----

    #[test]
    fn the_missing_keys_are_one_block_in_the_order_of_the_registry() {
        let (values, warnings) = run(b"STACK_DESCRIPTION=\"x\"\n");
        assert_eq!(values, pairs(&[("STACK_DESCRIPTION", "x")]));
        let lines = all_missing();
        let lines: Vec<&str> = lines[1..].iter().map(String::as_str).collect();
        assert_eq!(warnings, missing(&lines));
        assert_eq!(warnings.matches("Aviso:").count(), 1);
        assert!(warnings.lines().skip(1).all(|l| !l.starts_with("Aviso:")));
        // The empty file: every key.
        let (values, warnings) = run(b"");
        assert!(values.is_empty());
        let lines = all_missing();
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        assert_eq!(warnings, missing(&lines));
        assert!(!warnings.contains("--init"));
        assert!(!warnings.contains("ficam desligadas"));
    }

    #[test]
    fn a_commented_line_and_lookalike_keys_count_as_missing() {
        for (key, line, suggested) in [
            (
                "SENTRY_ENABLED",
                "# SENTRY_ENABLED=\"false\"",
                vec!["SENTRY_ENABLED=\"false\"".to_string()],
            ),
            (
                "SENTRY_ENABLED",
                "SENTRY_ENABLED_OLD=\"false\"",
                vec!["SENTRY_ENABLED=\"false\"".into()],
            ),
            (
                "JIRA_ENABLED",
                "JIRA_ENABLE=\"true\"",
                vec!["JIRA_ENABLED=\"false\"".into()],
            ),
            (
                "PRODUCTION_ENABLED",
                "PRODUCTION_ENABLED_OLD=\"true\"",
                vec![
                    production_note_line(),
                    "PRODUCTION_ENABLED=\"false\"".into(),
                ],
            ),
            (
                "STACK_DESCRIPTION",
                "# STACK_DESCRIPTION=\"x\"",
                vec!["STACK_DESCRIPTION=\"\"".into()],
            ),
        ] {
            let suggested: Vec<&str> = suggested.iter().map(String::as_str).collect();
            let (values, warnings) = run(&with(&[key], &[line]));
            assert_eq!(warnings, missing(&suggested), "{line}");
            assert!(!values.iter().any(|(k, _)| k == key), "{line}");
        }
    }

    #[test]
    fn a_malformed_or_invalid_line_counts_as_present() {
        for line in [
            "PRODUCTION_ENABLED=true",
            "PRODUCTION_ENABLED=\"true\" # comentário",
            "export PRODUCTION_ENABLED=\"true\"",
            "PRODUCTION_ENABLED = \"true\"",
        ] {
            let mut lines = vec!["# linha 1".to_string(), line.to_string()];
            lines.extend(blank_except(&["PRODUCTION_ENABLED"]));
            assert_eq!(
                run(&text(&lines)).1,
                malformed(2, "PRODUCTION_ENABLED"),
                "{line}"
            );
        }
        // The value warning first, then the missing keys (without the key of the line).
        let (_, warnings) = run(b"JIRA_ENABLED=\"sim\"\n");
        let lines = all_missing();
        let lines: Vec<&str> = lines
            .iter()
            .map(String::as_str)
            .filter(|l| !l.starts_with("JIRA_ENABLED="))
            .collect();
        assert_eq!(
            warnings,
            invalid(1, "JIRA_ENABLED", "sim", OFF) + &missing(&lines)
        );
    }

    #[test]
    fn the_missing_key_warning_never_shows_the_stack_description() {
        let (values, warnings) =
            run(b"STACK_DESCRIPTION=\"stack-secreta-19\"\nJIRA_ENABLED=\"true\"\n");
        assert_eq!(
            values,
            pairs(&[
                ("STACK_DESCRIPTION", "stack-secreta-19"),
                ("JIRA_ENABLED", "true")
            ])
        );
        assert!(!warnings.contains("stack-secreta-19"));
        let lines = all_missing();
        let lines: Vec<&str> = lines
            .iter()
            .map(String::as_str)
            .filter(|l| !l.starts_with("STACK_DESCRIPTION=") && !l.starts_with("JIRA_ENABLED="))
            .collect();
        assert_eq!(warnings, missing(&lines));
    }

    /// The suggested block pasted as it is in a file loads without any warning (its notes are
    /// comments, and the reader trims the two spaces).
    #[test]
    fn the_suggested_block_pasted_in_a_file_loads_without_warnings() {
        let (_, warnings) = run(b"");
        let pasted: String = warnings.lines().skip(1).map(|l| format!("{l}\n")).collect();
        let (values, warnings) = run(pasted.as_bytes());
        assert_eq!(warnings, "");
        let expected: Vec<(String, Vec<u8>)> = NICK_KEYS
            .iter()
            .map(|k| (k.name.to_string(), k.default.as_bytes().to_vec()))
            .collect();
        assert_eq!(values, expected);
    }

    // ---- the last line wins, bytes, NUL and the classes of the UTF-8 locale ----

    #[test]
    fn a_repeated_key_takes_the_last_accepted_line() {
        let file = with(
            &["JIRA_URL"],
            &["JIRA_URL=\"a\"", "JIRA_URL=\"b\"", "JIRA_URL=c"],
        );
        assert_eq!(value_of(&file, "JIRA_URL"), Some(b"b".to_vec()));
    }

    #[test]
    fn values_and_paths_are_bytes() {
        let mut file = with(&["STACK_DESCRIPTION"], &[]);
        file.extend_from_slice(b"STACK_DESCRIPTION=\"\xff\xfe x\"\n");
        assert_eq!(
            value_of(&file, "STACK_DESCRIPTION"),
            Some(b"\xff\xfe x".to_vec())
        );
        let loaded = load(b"/p\xff/nick.conf", b"");
        assert!(loaded.warnings.starts_with(b"Aviso: /p\xff/nick.conf n"));
    }

    /// `read` drops the NUL bytes of a line (bash can't hold them).
    #[test]
    fn nul_bytes_are_dropped() {
        let file = b"STACK_DESCRIPTION=\"a\0b\"\nJIRA_URL\0=\"x\"\n\0";
        let (values, _) = run(file);
        assert_eq!(
            values,
            pairs(&[("STACK_DESCRIPTION", "ab"), ("JIRA_URL", "x")])
        );
    }

    /// The classes [[:space:]] and [[:cntrl:]] of bash under a UTF-8 locale (glibc): U+3000 and
    /// U+2003 are spaces, U+00A0 and U+0085 are not; U+009B and U+2028 are controls.
    #[test]
    fn the_classes_are_those_of_a_utf8_locale() {
        let file = with(
            &["STACK_DESCRIPTION", "JIRA_URL"],
            &[
                "\u{3000}\u{2003}STACK_DESCRIPTION=\"x\"\u{3000}",
                "\u{a0}JIRA_URL=\"y\"",
            ],
        );
        let (values, warnings) = run(&file);
        assert_eq!(values[0], ("STACK_DESCRIPTION".into(), b"x".to_vec()));
        assert!(!values.iter().any(|(k, _)| k == "JIRA_URL"));
        assert_eq!(
            warnings,
            missing(&["JIRA_URL=\"\""]),
            "U+00A0 is not trimmed"
        );
        let file = with(
            &["SENTRY_ENABLED"],
            &["SENTRY_ENABLED=\"a\u{9b}b\u{85}c\u{2028}\""],
        );
        assert_eq!(run(&file).1, invalid(22, "SENTRY_ENABLED", "a?b?c?", OFF));
        // U+3000 right after the name: a near form.
        let file = with(&["SENTRY_ENABLED"], &["SENTRY_ENABLED\u{3000}=\"true\""]);
        assert_eq!(run(&file).1, malformed(22, "SENTRY_ENABLED"));
    }

    /// A line that is not valid multibyte text makes bash match it byte by byte: then only the
    /// ASCII spaces and controls count.
    #[test]
    fn an_invalid_line_is_matched_byte_by_byte() {
        let mut file = with(&["STACK_DESCRIPTION", "SENTRY_ENABLED"], &[]);
        file.extend_from_slice("\u{3000}STACK_DESCRIPTION=\"\u{ff}x\"\n".as_bytes());
        file.extend_from_slice(b"\xe3\x80\x80STACK_DESCRIPTION=\"\xff\"\n");
        file.extend_from_slice(b"SENTRY_ENABLED=\"\xc2\x9b\x1b\xff\"\n");
        let loaded = load(FILE.as_bytes(), &file);
        assert_eq!(
            loaded.values[0],
            ("STACK_DESCRIPTION", "\u{ff}x".as_bytes().to_vec()),
            "the valid line is trimmed; the invalid one is not, so it is no key line"
        );
        let expected = [
            format!("Aviso: {FILE}:23: valor \"").into_bytes(),
            b"\xc2\x9b?\xff".to_vec(),
            format!(
                "\" inválido para SENTRY_ENABLED (valores aceitos: \"true\", \"false\" ou \"\") \
                 — {OFF}\n"
            )
            .into_bytes(),
        ]
        .concat();
        assert_eq!(
            String::from_utf8_lossy(&loaded.warnings),
            String::from_utf8_lossy(&expected)
        );
        assert_eq!(loaded.warnings, expected);
    }

    // ---- the old .nick.conf in the cwd ----

    fn legacy(dir: &str, existing: &[&str]) -> Legacy {
        legacy_check(OsStr::new(dir), |path: &Path| {
            existing.iter().any(|e| Path::new(e) == path)
        })
    }

    #[test]
    fn without_the_old_file_the_check_is_silent() {
        assert_eq!(legacy("/p", &[]), Legacy::Silent);
        assert_eq!(legacy("/p", &["/p/.nick/nick.conf"]), Legacy::Silent);
    }

    #[test]
    fn both_files_warn_that_the_new_one_wins() {
        assert_eq!(
            legacy("/p", &["/p/.nick.conf", "/p/.nick/nick.conf"]),
            Legacy::Warning(
                "Aviso: /p/.nick.conf não é mais lido — a configuração vem de \
                 /p/.nick/nick.conf. Apague o arquivo antigo.\n"
                    .into()
            )
        );
    }

    #[test]
    fn only_the_old_file_is_an_error_with_the_mv() {
        assert_eq!(
            legacy("/p q", &["/p q/.nick.conf"]),
            Legacy::Error(
                "Erro: a configuração do projeto agora fica em .nick/nick.conf, e \
                 /p q/.nick.conf não é mais lido.\n\
                 Mova o arquivo e rode de novo (na raiz do projeto):\n  \
                 mkdir -p .nick && mv .nick.conf .nick/nick.conf\n\
                 Depois, versione .nick/nick.conf e o .nick/.gitignore que o nick cria na \
                 próxima execução.\n"
                    .into()
            )
        );
    }

    /// The dir is used as it comes (the $PWD of bash): "/" gives "//.nick.conf", and bytes that
    /// are not UTF-8 stay.
    #[test]
    fn the_dir_is_joined_literally() {
        let Legacy::Error(message) = legacy("/", &["//.nick.conf"]) else {
            panic!("an error");
        };
        assert!(message.starts_with(b"Erro: a configura"));
        assert!(
            message
                .windows(b", e //.nick.conf".len())
                .any(|w| w == b", e //.nick.conf")
        );
        let dir = OsStr::from_bytes(b"/p\xff");
        let result = legacy_check(dir, |path: &Path| {
            path.as_os_str().as_bytes() == b"/p\xff/.nick.conf"
        });
        let Legacy::Error(message) = result else {
            panic!("an error");
        };
        assert!(message.windows(4).any(|w| w == b"/p\xff/"));
    }
}

/// The skeleton and the answers of the form (NS-82): the `config_print_skeleton nick` and the
/// rule of the answers of `config_init` of the old lib/config/config.sh, against the files the
/// old bin/nick-init wrote (captured in nick/tests/fixtures/config/, the oracle after the bash).
#[cfg(test)]
mod skeleton_tests {
    use super::*;

    /// The nick.conf of the bin/nick-init with stdin empty (every default).
    const DEFAULTS: &str = include_str!("../tests/fixtures/config/nick.conf");
    /// The same, answering `https://j/browse/` to the question of the JIRA_URL.
    const JIRA_URL: &str = include_str!("../tests/fixtures/config/nick.conf.jira_url");

    #[test]
    fn without_values_the_skeleton_is_the_one_of_bash() {
        assert_eq!(skeleton(&[]), DEFAULTS);
    }

    #[test]
    fn with_the_jira_url_the_skeleton_is_the_one_of_bash() {
        assert_eq!(skeleton(&[("JIRA_URL", "https://j/browse/")]), JIRA_URL);
    }

    /// Values in two keys, in any order: only their lines change, with the value literal (no
    /// expansion, no escape).
    #[test]
    fn only_the_lines_of_the_keys_given_change_with_the_value_literal() {
        let value = "$HOME \\ ` = ação";
        for values in [
            [("STACK_DESCRIPTION", value), ("JAIL_ENABLED", "true")],
            [("JAIL_ENABLED", "true"), ("STACK_DESCRIPTION", value)],
        ] {
            let expected = DEFAULTS
                .replace(
                    "\nSTACK_DESCRIPTION=\"\"\n",
                    &format!("\nSTACK_DESCRIPTION=\"{value}\"\n"),
                )
                .replace("\nJAIL_ENABLED=\"false\"\n", "\nJAIL_ENABLED=\"true\"\n");
            assert_ne!(expected, DEFAULTS);
            assert_eq!(skeleton(&values), expected);
        }
    }

    /// The text hooks of the target team: no space at the end of a line, LF, a final \n, no
    /// shebang; and a blank line of a comment is a bare `#`.
    #[test]
    fn the_skeleton_is_clean_for_the_text_hooks() {
        let text = skeleton(&[]);
        assert!(text.ends_with('\n'));
        assert!(!text.contains('\r'));
        assert!(!text.starts_with("#!"));
        for line in text.lines() {
            assert!(!line.ends_with([' ', '\t']), "{line:?}");
            assert!(line.starts_with('#') || line.contains("=\""), "{line:?}");
        }
        assert_eq!(
            text.lines()
                .filter(|l| l.contains("=\"") && !l.starts_with('#'))
                .count(),
            NICK_KEYS.len()
        );
    }

    /// The skeleton is read with no warning, each key with its default.
    #[test]
    fn the_skeleton_is_read_with_no_warning() {
        let loaded = load(b"/x", skeleton(&[]).as_bytes());
        assert_eq!(String::from_utf8(loaded.warnings).unwrap(), "");
        assert_eq!(loaded.values.len(), NICK_KEYS.len());
    }

    const REFUSAL: &str = "Erro: a resposta não pode ter aspas duplas (\") nem caracteres de \
                           controle. Tente de novo.";

    /// The rule of the answers (D4): trimmed of space, tab and \n at both ends (the IFS of
    /// `read`); a quote or a control character (the [[:cntrl:]] of a UTF-8 locale) refused with
    /// the text of before; an accent, `$`, `\` and an empty answer accepted.
    #[test]
    fn the_answers_follow_the_rule_of_the_init() {
        for (raw, expected) in [
            ("https://j/browse/", "https://j/browse/"),
            ("  \t https://j/ \t\n", "https://j/"),
            ("a b", "a b"),
            ("", ""),
            ("  ", ""),
            ("ação $HOME \\ `x` =", "ação $HOME \\ `x` ="),
            // Only space, tab and \n are trimmed: a no-break space is kept (not [[:cntrl:]]).
            ("\u{a0}x\u{a0}", "\u{a0}x\u{a0}"),
        ] {
            assert_eq!(answer(raw), Ok(expected.to_string()), "{raw:?}");
        }
        for raw in [
            "a\"b",
            "\"",
            "a\u{1b}[31mb",
            "a\u{7f}",
            "a\u{85}b",
            "a\u{9b}b",
            "a\tb",
            "a\rb",
            "x\r",
            "a\u{2028}b",
            "a\u{0}b",
        ] {
            assert_eq!(answer(raw), Err(REFUSAL), "{raw:?}");
        }
        assert_eq!(ANSWER_REFUSAL, REFUSAL);
    }
}

/// The lines of each key and the missing keys (`locate`, NS-82), and the edition by lines
/// (`update`, A4): what the form saves in an existing nick.conf.
#[cfg(test)]
mod update_tests {
    use super::*;

    /// A complete file: KEY="" for each key, but `except`, then `extra`.
    fn file(except: &[&str], extra: &str) -> String {
        let mut text: String = NICK_KEYS
            .iter()
            .filter(|key| !except.contains(&key.name))
            .map(|key| format!("{}=\"\"\n", key.name))
            .collect();
        text.push_str(extra);
        text
    }

    fn index(name: &str) -> usize {
        NICK_KEYS.iter().position(|key| key.name == name).unwrap()
    }

    #[test]
    fn locate_gives_the_last_accepted_and_the_last_malformed_line_of_each_key() {
        let text = "# c\nJIRA_URL=\"a\"\nJIRA_URL=x\n  JIRA_URL=\"b\"\r\nJIRA_URL=y\nexport SENTRY_ENABLED=true\n";
        let layout = locate(text.as_bytes());
        assert_eq!(
            layout.lines[index("JIRA_URL")],
            KeyLines {
                valid: Some(3),
                malformed: Some(4)
            }
        );
        assert_eq!(
            layout.lines[index("SENTRY_ENABLED")],
            KeyLines {
                valid: None,
                malformed: Some(5)
            }
        );
        assert_eq!(layout.lines[index("TDD_ENABLED")], KeyLines::default());
        // Missing: every key never seen, in the order of the registry (the same as the warning).
        let missing: Vec<&str> = NICK_KEYS
            .iter()
            .map(|k| k.name)
            .filter(|n| !["JIRA_URL", "SENTRY_ENABLED"].contains(n))
            .collect();
        assert_eq!(layout.missing, missing);
    }

    /// A commented line and a lookalike key are no line of the key: it is missing.
    #[test]
    fn locate_and_the_warning_agree_on_the_missing_keys() {
        for text in [
            file(&[], ""),
            file(
                &["JAIL_ENABLED"],
                "# JAIL_ENABLED=\"true\"\nJAIL_ENABLED_X=\"1\"\n",
            ),
            file(&["TDD_ENABLED", "JIRA_URL"], "TDD_ENABLED=sim\n"),
            String::new(),
        ] {
            let layout = locate(text.as_bytes());
            let warnings = String::from_utf8(load(b"/f", text.as_bytes()).warnings).unwrap();
            for key in NICK_KEYS {
                let suggested = warnings.contains(&format!("\n  {}=\"", key.name));
                assert_eq!(
                    layout.missing.contains(&key.name),
                    suggested,
                    "{}: {text:?}",
                    key.name
                );
            }
        }
        assert_eq!(locate(b"").missing.len(), NICK_KEYS.len());
        assert_eq!(locate(file(&[], "").as_bytes()).missing, Vec::<&str>::new());
    }

    #[test]
    fn nothing_changed_and_nothing_missing_gives_the_same_bytes() {
        let text = file(&[], "# fim\nOUTRA=\"x\"\r\n");
        assert_eq!(update(text.as_bytes(), &[], false), text.as_bytes());
        assert_eq!(update(text.as_bytes(), &[], true), text.as_bytes());
    }

    /// With duplicates only the last accepted line changes; the comments, the unknown lines and
    /// the other duplicates stay byte by byte.
    #[test]
    fn a_change_replaces_only_the_line_that_counts() {
        let text = "# Comentário do time\nJIRA_URL=\"a\"\nX=1\nJIRA_URL=\"b\"\nJIRA_URL=quebrada\n";
        let out = update(text.as_bytes(), &[("JIRA_URL", "https://n/")], false);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "# Comentário do time\nJIRA_URL=\"a\"\nX=1\nJIRA_URL=\"https://n/\"\nJIRA_URL=quebrada\n"
        );
    }

    #[test]
    fn the_cr_of_crlf_is_kept_and_the_indentation_goes() {
        let text = "A=1\r\n  TDD_ENABLED=\"true\"  \r\nB=2\r\n";
        let out = update(text.as_bytes(), &[("TDD_ENABLED", "false")], false);
        assert_eq!(out, b"A=1\r\nTDD_ENABLED=\"false\"\r\nB=2\r\n");
    }

    /// A key with only a malformed line: fixed only when its field changed.
    #[test]
    fn a_malformed_line_is_fixed_only_when_its_field_changed() {
        let text = "JAIL_ENABLED=true\nexport JAIL_ENABLED=\"x\"\nZ=1\n";
        assert_eq!(update(text.as_bytes(), &[], false), text.as_bytes());
        let out = update(text.as_bytes(), &[("JAIL_ENABLED", "true")], false);
        assert_eq!(out, b"JAIL_ENABLED=true\nJAIL_ENABLED=\"true\"\nZ=1\n");
        // A valid line wins over a malformed one after it.
        let text = "JAIL_ENABLED=\"false\"\nJAIL_ENABLED=true\n";
        let out = update(text.as_bytes(), &[("JAIL_ENABLED", "true")], false);
        assert_eq!(out, b"JAIL_ENABLED=\"true\"\nJAIL_ENABLED=true\n");
    }

    /// The missing keys go at the end, in the order of the registry, each with its comment and the
    /// value of the field (or the default).
    #[test]
    fn the_missing_keys_are_appended_with_their_comment() {
        let text = file(
            &["JAIL_ALLOW_HOSTS", "STACK_DESCRIPTION", "TDD_ENABLED"],
            "",
        );
        let out = update(text.as_bytes(), &[("JAIL_ALLOW_HOSTS", "a.b c.d")], true);
        let key = |name: &str| NICK_KEYS[index(name)];
        let expected = format!(
            "{text}{}{}{}",
            key_block(&key("STACK_DESCRIPTION"), ""),
            key_block(&key("TDD_ENABLED"), "true"),
            key_block(&key("JAIL_ALLOW_HOSTS"), "a.b c.d"),
        );
        assert_eq!(String::from_utf8(out.clone()).unwrap(), expected);
        // Read back: nothing missing, no warning.
        assert_eq!(load(b"/f", &out).warnings, b"");
        // Without add_missing, nothing is appended (a change of a missing key has no line).
        assert_eq!(
            update(text.as_bytes(), &[("JAIL_ALLOW_HOSTS", "x")], false),
            text.as_bytes()
        );
    }

    #[test]
    fn a_file_without_the_final_line_break_gets_one_before_the_missing_keys() {
        let text = file(&["JAIL_ALLOW_HOSTS"], "");
        let text = text.trim_end_matches('\n');
        let out = update(text.as_bytes(), &[], true);
        let block = key_block(&NICK_KEYS[index("JAIL_ALLOW_HOSTS")], "");
        assert_eq!(String::from_utf8(out).unwrap(), format!("{text}\n{block}"));
        // An empty file gets the blocks right away.
        let out = String::from_utf8(update(b"", &[], true)).unwrap();
        assert!(out.starts_with("# STACK_DESCRIPTION: "), "{out}");
        assert_eq!(load(b"/f", out.as_bytes()).warnings, b"");
    }

    /// The last line without a line break changes too, still without one; the NUL bytes of the
    /// other lines stay.
    #[test]
    fn the_last_line_without_a_break_and_the_nul_bytes() {
        let text = b"A=\x001\nJIRA_URL=\"a\"";
        let out = update(text, &[("JIRA_URL", "b")], false);
        assert_eq!(out, b"A=\x001\nJIRA_URL=\"b\"");
    }
}

# Codex: agentes Codex

Vale para `nick/src/codex/` (`mod.rs`, `index.rs`, `nick.rules`) e para o argv do `codex` que o
nick monta. As regras gerais de arquivo de permissão estão no `QUALITY.md` (seção "Regras de
permissão dos agentes").

## Motor por agente

- Cada agente tem um motor, `Claude` ou `Codex` (`agents::Engine`), escolhido ao abri-lo (passo
  Motor do diálogo "Abrir agente": Tipo → Motor → Sessão → formulário → prévia) e gravado no
  banco. Basta um dos motores no PATH; a pré-seleção segue a sugestão ou a preferência, e o
  operador sempre decide.
- Não se troca o motor no meio de uma etapa: um agente novo de uma etapa que já tem um (de
  qualquer motor e em qualquer estado) começa do zero, dos arquivos do ticket (o plano e o
  review). O passo Motor avisa.
- O passo Motor avisa da pasta `<projeto>/.codex/` com o Codex selecionado. O nick nunca grava
  confiança na pasta (no `$CODEX_HOME/config.toml`).
- Escolher o Codex sem o `codex` no PATH é recusado na barra, com o passo aberto.

## Argv e módulo

- `nick/src/codex/` é o equivalente do `nick/src/claude/`, sem abstração comum de motor (o
  launcher decide com um `match`). Flags do Codex só em `src/codex/` (`CODEX_FLAGS`, `in_codex`),
  as do Claude só em `src/claude/`, e vice-versa; o `"-c"` e o `"-s"` sozinhos não entram na
  guarda (o `sh -c` do `editor.rs`).
- `codex::args` é o único lugar com flags do `codex`. Na ordem: `--no-daemon`, o modo
  (`--sandbox`) e logo depois `-c approval_policy="on-request"`, `--disable apps`,
  `-c developer_instructions=<string TOML>` (o aviso de não contornar e, com a jail, o aviso da
  jail do Codex), `-c project_doc_fallback_filenames=["CLAUDE.md"]`,
  `-c mcp_oauth_credentials_store="file"`, os MCPs do projeto (`mcp_servers.jira.url` com
  `JIRA_ENABLED`, `mcp_servers.sentry.url` com `SENTRY_ENABLED`) e, por fim, `--` e o prompt
  (sem o `--`, um prompt que começa com `-` vira opção).
- Todo argv declara `-c approval_policy="on-request"` logo depois do `--sandbox` (teste
  `every_argv_asks_on_request_right_after_the_mode`): sem o override, um `approval_policy =
  "never"` do usuário transformaria todo pedido das regras em recusa. Não reintroduza
  `approval_policy="untrusted"` (o `codex` recusa e sai com código 1).
- Os modos: com a jail, toda etapa usa `--sandbox danger-full-access` (o bwrap do `codex` não
  sobe dentro do ai-jail); sem a jail, Desenvolvimento usa `workspace-write` e as demais etapas
  `read-only`.
- O aviso de não contornar do Codex é o texto de `claude::permission_notice()` com `regras de
  permissão do Claude Code (deny e ask)` trocado por `regras de permissão do nick (deny e ask)`,
  uma vez só (`codex::permission_notice`; o teste quebra se a troca não acontecer).
- `codex::toml_basic_string` põe o texto entre aspas duplas com escape de `\`, `"`, `\n`, `\t` e
  controles (`\uXXXX`).
- Versão mínima `codex::VERSION_MIN`; `check_program` é a única `Command::new` de `src/codex/`
  (o caminho achado no PATH, `--version`, `stdin` nulo, `stderr` descartado, limite de 3 s).
  Versão menor ou ilegível, `codex` ausente, travado ou que não roda são recusados com uma
  mensagem que diz o que fazer.
- Só o launcher roda o comando de um agente
  (`only_the_launcher_runs_the_command_of_an_agent`; regra estreita `codex_launch_violations`):
  um `CommandBuilder::new("codex")` ou `Command::new("codex")` noutro lugar é violação. O
  subcomando `resume` fica em `src/codex/`, e o SQL do índice no módulo do Codex.

## Regras de permissão do Codex

- `nick/src/codex/nick.rules` é a tradução das regras do `permissions.json`, embutida com
  `include_str!` e a trava de compilação (ausente ou vazio quebra a compilação). Cada
  `prefix_rule` cita literalmente na `justification` as regras que traduz (`nick: sudo é negado
  (Bash(sudo *))`). Toda regra de deny tem uma `prefix_rule` `forbidden` que a cita, e toda de
  ask uma `prompt`; as exceções (`EXCEPTIONS`, com o motivo) são os 5 `Read(...)`
  (`nick/tests/codex.rs`).
- Sem a jail, as regras vão para `${CODEX_HOME:-$HOME/.codex}/rules/nick.rules`
  (`codex::rules_target`; `CODEX_HOME` vazio conta como ausente e um relativo é recusado), por
  `write_rules`: cria a pasta, não regrava um conteúdo igual, grava de forma atômica e nunca toca
  nos outros arquivos da pasta.
- Com a jail, as regras ficam em `<state_dir do nick>/codex/rules/` e entram somente leitura
  sobre as do Codex (`jail::codex_options`: `--map <rules_dir>:<home>/.codex/rules`, depois do
  `jail::options` e antes do `--`). Sem home, ou com `:` na pasta, recusa: o Codex nunca abre na
  jail sem as regras somente leitura.

## Sessão, retomada e vínculo

- O nick gera o UUID do agente (identidade e trava), mas não o passa ao `codex`: ele vai como
  marcador na primeira linha do prompt, `[nick-agent <uuid>]` (`codex::marker`; a única exceção
  da guarda da ponte, só essa forma e só em `src/codex/mod.rs`).
- O nick acha a sessão do Codex procurando o prefixo exato em `threads.title` do
  `state_5.sqlite`, com `threads.cwd` igual ao caminho físico do projeto, e só aceita exatamente
  uma linha com ID UUID minúsculo; grava em `resume_session_id`. `src/codex/index.rs` abre o
  índice só para leitura, por parâmetros, com espera máxima de 500 ms num bloqueio.
- Retomada e vínculo conferem `threads.id`, `cwd` e a presença do arquivo de `rollout_path`. O
  vínculo grava o UUID colado nas duas colunas de sessão, com `last_jail` NULL até a primeira
  execução.
- Os avisos da retomada vão como mensagem em `codex resume … -- <id> [mensagem]` (as
  `developer_instructions` novas são ignoradas na retomada); o aviso de mudança da pasta do
  ticket vai por último. O nick grava a jail efetiva de cada execução (`last_jail`) e só avisa
  quando ela mudou. O resultado da suíte (`suite.md`) vai na mesma mensagem, depois dos avisos.
- O `/clear` do Codex cria uma sessão independente; a retomada volta à conversa antiga.
- Revalide a descoberta da sessão e o comportamento após `/clear` a cada versão nova do Codex.

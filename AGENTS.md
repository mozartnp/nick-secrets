# Instruções do projeto

Este arquivo é lido em toda sessão, pelo Claude e pelo Codex. Ele guarda só as regras que
valem em toda tarefa e o índice das regras por assunto.

## Regras que valem sempre

- Antes de escrever, mudar ou revisar código, leia o `QUALITY.md`: as regras de código do
  projeto ficam lá.
- Nunca faça `git commit` sem aprovação explícita do usuário: termine, rode os testes, apresente
  o resumo e espere, mesmo que os testes passem.
- Rode `make test` antes de entregar.
- Siga TDD neste repositório: o teste que falha vem antes do código.
- Nunca escreva no `.nick/nick.conf` deste repositório: ele é a configuração real do projeto e
  fica com o operador.
- Sabotagem (mudar código de propósito para provar que um teste morde) só numa cópia descartável
  fora do repositório:
  - crie um diretório novo com `mktemp -d` na hora (ex: `copia="$(mktemp -d)"`) e anote o
    caminho. É proibido reaproveitar uma cópia anterior, usar um caminho fixo ou limpar uma
    cópia antiga, antes ou depois: para sabotar de novo, crie outro `mktemp -d`;
  - o cwd volta para a raiz entre chamadas, então o `cd "$copia"` vai no mesmo comando que roda
    a suíte (ex: `cd "$copia" && bash tests/run_all.sh`): os testes usam o cwd, e uma escrita
    sabotada rodada da raiz cai em dado real;
  - nunca chame o `claude` real fora de `case "$PATH" in *fake_claude*)`;
  - no fim, não apague a cópia: confira da raiz do repositório, com
    `git status --short --ignored`, que nada mudou ali, e informe o caminho da cópia no
    relatório;
  - o que a cópia leva está em `docs/regras/testes.md`.
- O ticket N do projeto é o NS-N do quadro NS do Jira: procure e atualize os tickets pelo MCP do
  Jira.

## Como mudar estas instruções

- Regra que vale em toda tarefa, ou cuja violação causa um dano que um revert não desfaz, fica
  neste arquivo; regra de código fica no `QUALITY.md`; regra de um assunto fica em
  `docs/regras/<assunto>.md` (no máximo 8 KiB), com uma linha no índice abaixo. Cada regra
  mora num lugar só: ao mover uma, apague a origem.
- Uma regra do projeto vai para estas instruções, nunca só para a memória do agente: o outro
  motor não a vê.
- Uma regra que mudou é substituída no lugar. A decisão antiga, ou a regra que deixou de
  valer, vira um registro em `.nick/HISTORY.md`, no formato do cabeçalho dele; registre só o
  que explica uma regra de hoje ou evita repetir um erro.
- Este arquivo e o `CLAUDE.md` (só a linha `@AGENTS.md`) somam no máximo 16 KiB.

## Índice de regras por assunto

Leia o arquivo do assunto só quando a tarefa tocar nele.

- Ao escrever ou rodar um teste, ou mexer em `tests/`, `bin/tests/`, `install/tests/`,
  `nick/tests/` ou no `Makefile`, leia `docs/regras/testes.md`.
- Ao mexer em `README.md`, `FAQ.md` ou `docs/*.md`, leia `docs/regras/documentacao.md`.
- Ao mexer em `nick/src/main.rs`, `lib.rs`, `exec.rs`, `deps.rs`, `version.rs`, `nick/build.rs`
  ou na estrutura do crate, leia `docs/regras/rust.md`.
- Ao mexer em `nick/src/db/`, leia `docs/regras/banco.md`.
- Ao mexer em `nick/Cargo.toml`, `nick/Cargo.lock`, `nick/deny.toml` ou `LICENSE`, leia
  `docs/regras/dependencias.md`.
- Ao mexer em `install/`, leia `docs/regras/instalador.md`.
- Ao mexer em `nick/src/config.rs`, `stage_models.rs`, `docs.rs`, `paths.rs` ou `projects.rs`, leia
  `docs/regras/configuracao.md`; no leitor do `nick.conf` (`config::load`, `locate`, `update`),
  leia também `docs/regras/configuracao-leitor.md`.
- Ao mexer em `auto_scrum/templates/` ou `nick/src/prompt.rs`, leia `docs/regras/prompts.md`.
- Ao mexer em `nick/src/stages.rs`, `tickets.rs`, `suggestion.rs`, `complexity.rs`,
  `engines.rs` ou `modules/`, leia `docs/regras/etapas.md`.
- Ao mexer em `nick/src/launcher/`, leia `docs/regras/launcher.md`.
- Ao mexer em `nick/src/jail/`, leia `docs/regras/jail.md`; na rede e nas portas da jail, leia
  também `docs/regras/jail-rede.md`; no home, no clipboard ou no aviso ao agente, leia também
  `docs/regras/jail-ambiente.md`.
- Ao mexer em `nick/src/checks.rs`, `nick/src/checks/`, `nick/src/db/checks.rs`, `nick/src/app/suite.rs` ou
  `nick/src/ui/suite.rs`, leia `docs/regras/suite.md` e, no resumo, `docs/regras/suite-resumo.md`;
  na venv da suíte, no `a` ou no pedido ao agente, leia também `docs/regras/suite-agente.md`.
- Ao mexer em `nick/src/giveback.rs`, `nick/src/db/givebacks.rs`, `nick/src/app/giveback.rs` ou
  `nick/src/ui/giveback.rs`, leia `docs/regras/devolucao.md`.
- Ao mexer em `nick/src/claude/`, leia `docs/regras/claude.md`.
- Ao mexer em `nick/src/codex/`, leia `docs/regras/codex.md`.
- Ao mexer em `nick/src/agents.rs`, `agent_session.rs`, `terminal.rs` ou `launch.rs`, leia
  `docs/regras/agentes.md`.
- Ao mexer em `nick/src/ui.rs`, `app.rs`, `bindings.rs`, `keys.rs` ou `editor.rs`, leia
  `docs/regras/tui.md`.
- Ao mexer em `nick/src/tree.rs`, `epics.rs`, `mascot.rs`, `marquee.rs` ou no desenho da árvore
  e do painel, leia `docs/regras/tui-arvore.md`.
- Ao mexer em `nick/src/snapshot.rs`, leia `docs/regras/snapshot.md`.
- Ao mexer em `nick/src/repetition/` ou `docs/repeticao.md`, leia `docs/regras/repeticao.md`.
- Ao mexer em `nick/src/usage.rs`, `quality.rs`, `variants.rs` ou nas tabelas de consumo, leia
  `docs/regras/metricas.md`.
- Ao mexer em `nick/src/instructions.rs`, `nick/src/instructions/`, `nick/src/stacks.rs`,
  `nick/src/stacks/` ou `docs/instrucoes.md`, leia `docs/regras/padrao-instrucoes.md`; na
  validação, no alerta ou no ticket de limpeza, leia também
  `docs/regras/padrao-instrucoes-validacao.md`.

## Histórico

Consulte `.nick/HISTORY.md` só em caso de dúvida sobre o motivo de uma regra ou decisão
antiga; busque pelo ID do ticket ou pelo assunto (ex: `grep -n -A5 'NS-41' .nick/HISTORY.md`)
e leia só o trecho. Nunca carregue o arquivo inteiro.

Fim das instruções: 50136256.

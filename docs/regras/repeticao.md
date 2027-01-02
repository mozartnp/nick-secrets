# Repetição controlada e avaliação

Vale para `nick/src/repetition/`, `nick/src/db/repetition.rs`, `nick/src/exec.rs` e o guia
`docs/repeticao.md` (que entra no `DOC_SCOPE` do `tests/test_legacy_refs.sh`: não pode citar o
que já saiu do repositório).

A repetição e o juiz ignoram `STAGE_MODELS` e `STAGE_EFFORTS`. Isso mantém comparáveis as
rodadas já executadas. Essas chaves valem para as sessões interativas.

## Rodada

- `nick repeticao <projeto> [<caso>]` é uma das exceções à regra "tudo pela TUI" (`rust.md`).
  A confirmação exige um terminal (`std::io::IsTerminal`), sem flag para pulá-la. TUI e
  subcomando podem rodar juntos (o banco tem `busy_timeout`); o subcomando grava só nas tabelas
  da repetição e, por upserts em transações curtas, em `variants` e `usage_quotas`.
- Sem interação: `claude -p --output-format json --permission-mode auto --strict-mcp-config` ou
  `codex exec --json --sandbox <…> -c approval_policy="never" --disable apps`
  (`claude::headless_args`, `codex::exec_args`, por `launcher::prepare_headless`, que reaproveita
  o aviso, as regras e a jail de uma abertura). Sem MCP: os tipos que precisam de MCP
  (`po_jira`, `po_sentry`, `tech_leader_jira`, `po_discussion`, `po_epic_plan`) ficam fora.
- O prompt é o renderizado seguido de `prompt::NO_QUESTIONS_BLOCK` e de
  `.nick/repeticao/<caso>/respostas.md` (`prompt::without_questions`): os blocos de prompt só
  existem no `prompt.rs`.
- Isolamento num repositório temporário raso, nunca numa worktree: `git init` numa pasta de
  `<estado>/repeticao/tmp/` e `fetch --depth=1 file://<projeto> <STATE> <BASE>`, apagada ao fim de
  cada execução. O `nick.conf` é lido uma vez pela rodada (`launcher::config_bytes`) e passado a
  todas as execuções. O `git::prepare` confere o `.nick` antes de limpar as pastas de baixo.
- `repetition_git_violations` (`tests/agent.rs`) proíbe `push`, `pull`, `clone`, `remote`, `gc` e
  qualquer `fetch` que não seja do repositório temporário.
- `BASE` vazio: o pai do `STATE` quando ele é `refs/nick/review/*`, senão o próprio `STATE`.
- Ordem intercalada (padrão #1, variante #1, padrão #2…); cada execução grava o fingerprint do
  prompt, igual para o padrão e para uma variante sem template próprio.
- O plano e o review que o agente grava são lidos por `openat` com `O_NOFOLLOW`, uma pasta por
  vez, com `O_NONBLOCK`: só arquivo comum de até 1 MiB; link ou fifo faz a execução falhar. O
  texto do Codex vem do `--json` (o último `agent_message` com fase `final_answer`), nunca de
  `--output-last-message`.
- O resultado, a saída e a medição vêm antes do diff; um diff que falha transforma `ok` em
  `failed`. Uma gravação recusada no banco para a rodada antes do próximo agente, tenta marcá-la
  `failed` e sai com 1; um erro de leitura nunca vira "nada gasto".
- Execuções e consumo da repetição ficam nas tabelas próprias e não entram no consumo do projeto
  nem dos tickets.

## Limites de cota

- Codex: a soma das execuções de repetição do motor na janela semanal atual mais a estimativa,
  até 20 pp; no dia local, até 10 pp. A estimativa é a mediana das execuções `ok` do mesmo caso e
  variante, ou do mesmo tipo. O nick confere de novo antes de cada execução, com o gasto e a
  mediana atuais, e para antes da que passaria do limite; quantas cabem é o maior prefixo que
  cabe nos dois limites juntos. As somas de f64 usam `fold(0.0, …)`.
- Sem leitura (o Claude sempre; o Codex sem a janela semanal ou a estimativa), o operador dá o
  número máximo de execuções antes da confirmação; `0` cancela com saída 0. `Ctrl+C` mata o
  grupo do agente, marca a rodada como parada e sai com 130.
- O resumo avisa quando há um agente Codex ativo (medida inflada) e quando a jail está desligada
  ("A jail está desligada: o agente roda sem operador e sem sandbox do nick.").

## Avaliação

- Avaliação às cegas, uma saída por vez no editor; o sorteio Fisher–Yates usa bytes do SQLite e
  grava as letras na primeira avaliação; marcação e observação de cada saída numa transação.
- O juiz é opcional, recebe uma saída por chamada e só tipo, critérios, saída, os problemas
  extraídos e os defeitos conhecidos; nunca a identidade do participante, o prompt, o diff, o log
  nem as medições. Nomes de variantes e modelos viram `[oculto]`. Roda numa pasta temporária, sem
  `nick.conf` nem montagens; o Claude com `--tools ""` (exceto `StructuredOutput`), o Codex
  `read-only`, sem configuração do usuário, apps nem shell; registros de ferramentas no JSONL são
  recusados. Uma resposta inválida não exclui a saída da avaliação humana.
- O resultado usa a avaliação humana completa ou, na falta dela, a do juiz, com os grupos
  separados por fonte, versão do caso, motor e fingerprint do juiz; a escolha final é do
  analista, e o banco registra a decisão sem alterar variantes. Só a avaliação humana compara
  alarmes falsos; só há concordância com as duas fontes.
- O executor com prazo é `nick/src/exec.rs` (`run_captured`, `wait`, `kill_group`), comum à
  captura do `snapshot.rs` e à repetição. A suíte antes do Review usa `run_logged`, do mesmo
  arquivo: a saída vai para um log com teto, com cancelamento.

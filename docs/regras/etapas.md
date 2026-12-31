# Etapas e plano

Vale para `nick/src/stages.rs`, `tickets.rs`, `suggestion.rs`, `complexity.rs`,
`engines.rs`, `modules/` e para o fluxo PO → Tech Leader → Desenvolvimento → Review.

## Plano e docs do ticket

- Tudo o que é de um ticket fica em `.nick/docs/<ID>/` no projeto alvo, com nome fixo:
  `.nick/docs/<ID>/plan.md` (o plano do Tech Leader, o padrão do caminho do plano no Dev e no
  Review), `.nick/docs/<ID>/review.md` (o resultado do Review, sempre no mesmo caminho, não
  perguntado) e os prints de validação e outros artefatos que comprovem o trabalho. O PO pode
  gravar o plano geral do épico em `.nick/docs/<ID do épico>/po_plan.md`.
- O plano termina com três seções fixas, nesta ordem: `## Critérios de aceite` (herdada do
  ticket ou definida pelo Tech Leader), `## Habilidades necessárias` e `## Complexidade`.
- O ID vira nome de pasta, então é validado antes de virar caminho (`tickets::jira_id_valid`,
  a única cópia da regra): recusa vazio, exatamente `.`, qualquer `/`, qualquer `..`, qualquer
  espaço e qualquer caractere de controle. A mensagem não ecoa o valor digitado.
- Os planos antigos em `<projeto>/docs/plans/` não são migrados: no Dev e no Review, se
  `.nick/docs/<ID>/plan.md` não existe, cada `docs/plans/<ID>_*.md` (fora o
  `docs/plans/<ID>_review.md`) gera uma linha de aviso com o caminho
  (`prompt::legacy_plan_warnings`). Nenhum template cita `<projeto>/docs/plans/`.

## Pontos de entrada

- Não existe encadeamento automático entre etapas: o ticket que sai do PO é levado à mão para o
  Jira, e o Tech Leader, o Dev e o Review são abertos depois, à parte.
- Os pontos de entrada do PO (`po`, `po_discussion`, `po_jira`, `po_sentry`) são o mesmo papel,
  com os mesmos critérios de validade e o mesmo formato de ticket
  (`PO_VALIDATION_BLOCK`/`PO_TICKET_FORMAT_BLOCK`); muda só a entrada. O `po_discussion` começa
  só com um assunto e conversa antes de aplicar os critérios.
- `po_jira` e `tech_leader_jira` recebem o link de um ticket que já existe (`JIRA_LINK`, nunca
  `JIRA_ID`: o ID real só é conhecido depois da busca) mais uma descrição extra opcional
  (`DESCRIPTION`). O template manda buscar pelo MCP do Jira do projeto alvo título, ID,
  descrição e anexos de imagem, considerando o conteúdo dos anexos; anexos de vídeo ficam fora.
- Se a busca no Jira falhar (link inválido, ticket não encontrado, MCP indisponível ou não
  configurado), o agente avisa o analista e pede que resolva o link ou o acesso; só se não der,
  encerra e orienta a recomeçar pela opção manual do papel ("PO - Criar ticket" ou "Tech Leader
  - Criar plano"), sem coletar a descrição na mesma sessão nem presumir que a descrição extra
  basta.
- O nick não configura nem anexa os MCP (Jira, Sentry): eles vivem no `<projeto>/.mcp.json`
  alvo, carregado pelo agente a partir do cwd.
- `JIRA_ENABLED` decide se as opções "PO - Criar ticket a partir do Jira" e "Tech Leader - Criar
  plano a partir do Jira" aparecem; cada uma fica logo depois do par manual do seu papel.
- `po_sentry` ("PO - Criar ticket a partir do Sentry") recebe só o link do issue
  (`SENTRY_LINK`, dado de entrada, nunca chave de configuração nem `JIRA_LINK` reaproveitada)
  mais a descrição extra opcional (`DESCRIPTION`), sem título. O template manda buscar o issue
  pelo MCP do Sentry antes de analisar (erro, stack trace, frequência, usuários afetados) e
  tratar a descrição extra como complemento, nunca como substituta da busca. O `po` tem um
  comportamento só: título obrigatório e descrição pelo editor, com ou sem `SENTRY_ENABLED`.
- O fallback do `po_sentry` tem duas etapas: se a busca falhar, pede ao analista que corrija o
  link ou o acesso; se não der, pede o traceback ou os detalhes colados na conversa e segue com
  eles, sem mandar recomeçar por outra opção (diverge de propósito do `po_jira`).
- `SENTRY_ENABLED` decide se a opção `po_sentry` aparece (depois dos outros pontos de entrada do
  PO e antes de "Tech Leader - Criar plano") e monta `SENTRY_BLOCK_PO` (só manda referenciar no
  ticket um link do Sentry ou de erro externo; vale para os quatro pontos de entrada do PO) e
  `SENTRY_BLOCK_TL` (leva a referência adiante). As instruções de buscar pelo MCP e de fallback
  são texto fixo do `po_sentry.md`, nunca do bloco compartilhado. Só o PO acessa o Sentry.

## Etapa do ticket

- No Review de um projeto com `REVIEW_CHECKS`, a suíte roda antes de o agente abrir (`suite.md`).
  Rodá-la, repeti-la, cancelá-la ou devolver ao Dev a suíte ou o Review (`devolucao.md`) nunca muda a
  etapa por si; um Desenvolvimento novo aberto pela devolução segue a regra abaixo.
- A etapa avança na abertura de agente por `tickets::advance_on_agent_opening`, chamado só pelo
  `App::open_agent`, depois do `launcher.spawn` com sucesso e só para agente de ticket. Ele relê
  o ticket do banco (outro nick pode ter mudado a etapa) e só grava quando a etapa do agente é
  posterior à do ticket, mesmo pulando etapas; nunca tira um ticket de Concluído nem de
  Rejeitado. Uma falha no avanço não encerra o agente: só a barra avisa. A retomada, a troca de
  foco e um `spawn` que falha não avançam.
- Toda mudança de etapa vai para o histórico com a origem (`operator` ou `agent_opening`); uma
  mudança para Rejeitado guarda o motivo.
- Editar o ID renomeia `.nick/docs/<ID>/` com `renameat2(RENAME_NOREPLACE)` (um destino que
  apareceu nunca é sobrescrito) e só depois atualiza o banco.

## Sugestão de motor

- O `## Complexidade` do plano segue o formato que `complexity.rs` lê (o bloco
  `TECH_LEADER_PLAN_RULES_BLOCK` usa o mesmo título e os mesmos rótulos), fora de cercas de
  código, com `Nota: <inteiro de 0 a 10>` e uma `Justificativa`.
- No Desenvolvimento, o nick lê `.nick/docs/<chave>/plan.md` (até 1 MiB; `docs::read_plan`
  recusa chave inválida antes de montar o caminho): nota de 0 a 6 sugere Codex; a partir de 7,
  ou sem bloco, bloco inválido ou plano não encontrado, Claude (`complexity::suggest`).
- No Review, a sugestão é o motor oposto ao do último agente de Desenvolvimento do ticket (o de
  maior `id`, `Db::last_engine_of_stage`); sem Dev, o preferido efetivo (`suggestion::for_review`).
- A sugestão nunca decide: o operador escolhe com ↑/↓, na ordem Tipo → Motor → Sessão →
  formulário. Com o motor sugerido ausente no PATH, a outra opção vem pré-selecionada, com aviso.
  A sugestão e a escolha são gravadas no mesmo `INSERT` do agente.
- As variantes de prompt por agente estão em `docs/regras/metricas.md`.

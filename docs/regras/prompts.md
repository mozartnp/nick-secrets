# Templates de prompt

Vale para `auto_scrum/templates/*.md` e `nick/src/prompt.rs`. As regras gerais de template
Markdown de prompt estão no `QUALITY.md` (seção "Templates Markdown de prompt").

## Texto dos templates

- Os templates (`auto_scrum/templates/*.md`) ficam em português (PT-BR), tanto as instruções
  quanto os dados de entrada, não em inglês. Termos técnicos (TDD, ORM, CBV) continuam em inglês
  dentro do texto.
- O template nunca tem um `if`: o texto que depende de uma flag vem de uma variável de bloco
  (ex: `${SENTRY_BLOCK_TL}`) montada por `prompt::blocks` (`nick/src/prompt.rs`).
- As variáveis de template são só as do `enum Variable`. Uma variável nova entra no `enum`
  (`ALL`, `name` e `value`), e o teste
  `the_variables_of_the_templates_are_exactly_the_19_of_the_enum` cobra que os templates usem
  exatamente essas. Uma variável desconhecida fica literal no prompt.
- `${CHECKS_BLOCK_REVIEW}` leva o resultado da suíte (`suite.md`) e manda não repeti-la inteira, ou
  o pedido para o agente rodá-la (`suite-agente.md`), conforme o `prompt::ReviewSuite`.
  Sem suíte é vazio, e o prompt do Review fica byte a byte igual ao de antes. A prévia mostra um
  marcador no lugar do resultado, que ainda não existe.
- `${GIVEBACK_BLOCK_DEV}` leva ao Desenvolvimento novo o que volta para correção (`devolucao.md`);
  sem devolução é vazio, e o prompt fica byte a byte igual ao de antes.
- Um valor nunca é relido: uma descrição com `${TITLE}` chega ao prompt assim, literal.
- Uma variável de outra etapa usada num template cuja etapa não a preenche é substituída por
  vazio sem erro. O `tech_leader_jira.md` nunca usa `${JIRA_ID}` (o ID só é conhecido depois que
  o Tech Leader busca no Jira): ele usa texto literal (`<ID-do-ticket>`, "o ID do Jira que você
  acabou de buscar"), e um teste garante que essa string nunca entra no arquivo. Template novo,
  ou que ganhe variável nova, ganha um teste do conjunto exato das variáveis dele.
- O texto compartilhado por mais de um template do mesmo papel (pontos de entrada diferentes,
  ex: `tech_leader`/`tech_leader_jira`, `po`/`po_discussion`/`po_jira`/`po_sentry`) mora num
  bloco de `prompt::Blocks` (`PO_VALIDATION_BLOCK`, `PO_TICKET_FORMAT_BLOCK`,
  `TECH_LEADER_PLAN_RULES_BLOCK`), nunca repetido em mais de um `*.md`
  (`the_shared_texts_live_only_in_the_blocks`).
- Não entra num bloco compartilhado o que depende do dado de entrada daquele ponto de entrada,
  mesmo que pareça igual: a seção "DADOS DE ENTRADA" de cada template, ou a frase com o nome do
  arquivo do plano (`${JIRA_ID}` no `tech_leader.md`, texto literal no `tech_leader_jira.md`).
- A única exceção ao isolamento entre papéis é a lista de nove classes de casos de borda
  (`EDGE_CASES`). O plano do Tech Leader incorpora a lista e o Review a recebe por
  `${EDGE_CASES_BLOCK_REVIEW}`, uma das 19 variáveis. Os trechos sobre a matriz e a correção
  da classe inteira são iguais com a TDD ligada ou desligada.
- Nos demais casos, papéis diferentes não compartilham bloco: o parágrafo que manda salvar os prints de validação
  em `.nick/docs/<ID>/` é literal em `development.md` e em `review.md`.

## Blocos condicionais (flags)

- `prompt::blocks` monta cada bloco só quando a flag está ativa: `"true"` exato liga o Sentry, a
  permissão e a produção; só `"false"` exato desliga a TDD (qualquer outro valor, vazio
  incluído, a mantém ligada: um erro de digitação nunca tira a TDD de um projeto com testes).
- O bloco que vale para vários templates de um papel é embutido num bloco compartilhado em vez
  de o template referenciá-lo direto: `SENTRY_BLOCK_PO`, `PERMISSION_BLOCK_PO` e
  `PRODUCTION_BLOCK_PO` entram no `PO_VALIDATION_BLOCK`; `TDD_BLOCK_TL` e
  `TDD_CRITERIA_BLOCK_TL` entram no `TECH_LEADER_PLAN_RULES_BLOCK`. Por isso os blocos de dentro
  são montados antes dos de fora.
- Um bloco que pode ficar vazio começa com `\n` (ex: `TDD_CRITERIA_BLOCK_TL`,
  `PERMISSION_BLOCK_PO`), para não deixar linha em branco quando vazio.
- `STACK_DESCRIPTION` vazia faz a frase da stack sumir inteira (um ponto), em vez de um texto
  genérico.
- `PRODUCTION_BLOCK_PO` entra no `PO_VALIDATION_BLOCK` logo depois do de permissão; vale para os
  quatro pontos de entrada do PO. Com `"true"`, o `PO_VALIDATION_BLOCK` fica byte a byte igual ao
  de antes da flag, inclusive a ordem permissão → produção (teste com referência fixa).
  Desligada, só a linha da pergunta sai. Tech Leader, Desenvolvimento e Review não falam de
  produção.
- Os blocos da TDD:

| Bloco | Onde entra | Desligada (`"false"`) |
|---|---|---|
| `TDD_BLOCK_TL` | no `TECH_LEADER_PLAN_RULES_BLOCK` | sai a frase da metodologia TDD; o plano não exige testes automatizados nem planeja infraestrutura de testes que o ticket não peça |
| `TDD_CRITERIA_BLOCK_TL` | no `TECH_LEADER_PLAN_RULES_BLOCK`, no fim de `## Critérios de aceite` | o plano diz como cada critério será verificado (ligada, vazio) |
| `TDD_BLOCK_DEV` | `development.md` | cada critério é verificado pela forma do plano; a suíte só roda se existir; o resumo diz como cada critério foi verificado |
| `TDD_BLOCK_REVIEW` | `review.md` | a suíte só roda se existir; cada critério é validado pela forma do plano |

- Ligada, cada prompt sai byte a byte igual ao de antes da flag (testes com referência fixa).
  Desligada, nenhum texto do nick menciona TDD; uma `STACK_DESCRIPTION` com "TDD" continua
  aparecendo (é dado do projeto).

## Reaproveitar o que já existe

- Tech Leader, Desenvolvimento e Review recebem a regra de procurar o que já existe antes de
  criar (código, dependências, convenções), adaptar sem mudar o comportamento do que já
  funciona e só com reuso real. O PO não a recebe (`the_po_blocks_never_get_the_reuse_rule`).
- Tech Leader: mapeia o reaproveitamento no plano (o que reaproveitar, a adaptação necessária e
  como verificar que o comportamento anterior se manteve, nos critérios de aceite). O texto
  fica no `TECH_LEADER_PLAN_RULES_BLOCK`, depois da regra de perguntar se faltar informação e
  antes do trecho de TDD.
- Desenvolvimento: segue o reaproveitamento do plano; para o que o plano não previu, procura
  antes de criar; avisa o analista antes de adaptar código existente de um jeito que o plano não
  previu. Review: trata como problema o código que duplica algo existente e a dependência nova
  que faz o mesmo que uma presente, dizendo o que reaproveitar, e confere que as adaptações
  mantiveram o comportamento. Os dois textos são literais em `development.md` e `review.md`.
- O texto da regra é o mesmo byte a byte com a TDD ligada ou desligada e com qualquer
  `STACK_DESCRIPTION` (`the_reuse_paragraph_is_the_same_with_and_without_stack_and_tdd`): ele
  não cita "TDD" nem tem `${`. A regra não tem flag.
- Os prompts de referência ficam em `bin/tests/fixtures/prompts/<suíte>_<cenário>/<tipo>.md`,
  comparados com o `prompt::render` em `nick/tests/prompt_fixtures.rs`. Regrave só quando um
  template ou bloco muda de propósito, e leia o diff antes de aceitar:
  `cargo test --test prompt_fixtures -- --ignored write_prompt_fixtures`.

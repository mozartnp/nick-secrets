# Devolução ao Desenvolvimento

Vale para `nick/src/giveback.rs`, `nick/src/db/givebacks.rs`, `nick/src/app/giveback.rs` e
`nick/src/ui/giveback.rs`: a tecla `b`, que leva a suíte que falhou e o Review que reprovou ao
agente de Desenvolvimento do ticket.

## O que está pendente

- `giveback::pending` é a regra, pura: sem banco nem disco. Para um agente, é o que ele ainda não
  recebeu de:
  - a última suíte conclusiva do ticket (`giveback::is_conclusive`), se não passou;
  - a última rodada do `review.md`, se foi reprovada.
- Com a última rodada aprovada, só volta uma suíte que começou depois dela e falhou.
- Uma suíte pedida ao agente (`by_agent_at`, `suite-agente.md`) nunca volta: a falha dela era do
  ambiente. Se ela é a última conclusiva, nenhuma suíte volta, nem uma anterior.
- A identidade de uma rodada é o `gravada_em`, não o número. Os instantes são comparados como
  instantes, nunca como texto.
- Rodada desatualizada: o último pedido ao Review (abertura, entrega de suíte ou pedido de suíte) é
  mais novo que ela. O nick pergunta `(s/N)` antes do diálogo ou, se só a opção escolhida leva a
  rodada, no `Enter`. Se o pedido chega com a prévia aberta, ela volta com o aviso e pede outra
  confirmação.
- Cada verificação lê o `review.md` uma vez (`Source`): as contagens, os defeitos e os dois
  destinatários saem da mesma versão.
- Acima de 1 MiB, só as rodadas são lidas: uma aprovação ainda barra a suíte anterior a ela, e uma
  reprovação conta como relatório que não pode ser lido.
- Um `review.md` que não pode ser lido não impede a suíte de voltar, e o diálogo diz que ele não
  vai; sem suíte, a devolução é recusada.

## Destino

- `b` vale no ticket, no agente de Review e no nó da suíte. O destino é o último Desenvolvimento não
  arquivado do ticket: vivo, a mensagem é colada; parado, ele é retomado com ela. A outra opção, e a
  única sem agente, é um Desenvolvimento novo.
- Um agente novo não recebeu nada: leva tudo o que vale agora, também o que o anterior já tinha. O
  diálogo lista o que vai na opção marcada.
- O diálogo mostra o tamanho atual do contexto (`Db::agent_context`: a última chamada fora de
  subagente, nunca o pico) ou "sem dados", também quando essa chamada não tem a medida. Estritamente acima de `CONTEXT_LIMIT`, diz `GRANDE` e
  marca de início o agente novo; a escolha é do operador. `CONTEXT_LIMIT="0"` desliga a sugestão.
- Recusas: ticket fechado ou oculto (as de abrir agente), suíte rodando no ticket, agente ativo em
  outro nick, nada pendente.
- No `Enter`, o pendente é lido de novo. Se algo que o operador viu mudou, o diálogo volta
  atualizado e nada é entregue.

## Mensagem

- O corpo é um só (`prompt::giveback_body`) na colagem, na retomada e no prompt novo: do Review, o
  caminho, as contagens e a lista de defeitos (até `GIVEBACK_DEFECTS_BYTES`), nunca o texto inteiro;
  da suíte, o resumo (`suite.md`). O que vem do projeto vai marcado como dado.
- No agente novo, ela entra por `${GIVEBACK_BLOCK_DEV}` e aparece na prévia. Se ela mudou até a
  confirmação, a prévia volta atualizada. Um template de variante sem a variável não leva a
  mensagem: o nick avisa, e nada é gravado como entregue. Vale o bloco inteiro com o corpo
  (`prompt::has_giveback_block`), nunca uma frase dele.
- A mensagem de um agente novo é do fluxo em andamento (`State::fresh`). Fechar o fluxo em qualquer
  passo, começar outro ou vincular uma sessão a descarta: ela nunca vai para um agente aberto depois.

## Entrega

- A colagem não leva Enter, e o foco vai para o terminal. Um terminal sem bracketed paste a recusa.
- A retomada tem todas as recusas do `r`. O diálogo já é a pergunta: não há um segundo `(s/N)`.
- Antes da colagem, da retomada e da abertura, o código da rodada reprovada é guardado
  (`snapshot.md`). Uma entrega conta como o último Desenvolvimento, então o código já alterado nunca
  é guardado como o da rodada.
- Só o que aconteceu é gravado, numa transação (`Db::insert_development_delivery`): a linha em
  `development_deliveries` (`opening`, `pasted` ou `resumed`, com a suíte, a rodada, o contexto e a
  hora) e a decisão da suíte, se ainda não havia uma. Cancelar ou falhar deixa o nó da suíte
  esperando.
- Se o banco recusa o registro, ele fica em memória, e o próximo `b` só o repete, sem entregar de
  novo. Se o agente foi excluído até lá, o registro é abandonado.
- As linhas são presas ao `usage_agents` e sobrevivem à exclusão do agente. São a base da comparação
  do `u` (`metricas.md`).
- Nada aqui grava em `ticket_stage_changes`. Só a abertura de um agente avança a etapa
  (`etapas.md`).

## Limitações

- A colagem é gravada mesmo que o operador não aperte Enter. O mesmo agente não a recebe de novo pelo
  `b`: peça que ele leia o `review.md`.
- Abrir um Desenvolvimento novo não encerra o antigo: os dois ficam no mesmo código, e o diálogo só
  avisa.
- A captura do código é síncrona: a tela pode parar por até 15 s.

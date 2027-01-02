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
- Cada verificação lê o `review.md` uma vez (`Source`). As contagens, os defeitos e os pendentes
  de todos os destinatários saem da mesma versão.
- Acima de 1 MiB, só as rodadas são lidas: uma aprovação ainda barra a suíte anterior a ela, e uma
  reprovação conta como relatório que não pode ser lido.
- Um `review.md` que não pode ser lido não impede a suíte de voltar, e o diálogo diz que ele não
  vai; sem suíte, a devolução é recusada.

## Destino

- `b` vale no ticket, no agente de Review e no nó da suíte. Lista todos os Desenvolvimentos não
  arquivados do ticket em ordem decrescente de ID, seguidos da opção de abrir um novo. Sem agentes,
  só aparece essa opção. Cada agente mostra motor, abertura, estado e contexto.
- A sugestão é o agente da última entrega entre os listados (maior `development_deliveries.id`,
  inclusive `opening`). Sem entregas, é o último aberto. A sugestão vale mesmo se ele já recebeu
  tudo ou está em outro nick.
- O contexto vem da última chamada fora de subagente, entre todas as sessões (`Db::agent_contexts`).
  Sem medida nessa chamada, aparece "sem dados". Estritamente acima de `CONTEXT_LIMIT`, aparece
  `GRANDE`. Só quando o sugerido passa do limite a marca inicial vai para o novo. Zero desliga
  esse aviso e essa troca.
- `↑`/`↓` ou `k`/`j` mudam a escolha sem dar a volta. O alto mostra só o que falta ao escolhido.
  O novo leva tudo o que vale agora. A janela mantém a opção marcada inteira e indica quantas
  ficaram acima e abaixo. `Esc` cancela.
- Um agente em outro nick, sem pendências ou só com relatório ilegível continua na lista se
  outro pode receber. Nele, `Enter` explica o motivo e mantém o diálogo. Se há agentes e nenhum
  pode receber, o nick recusa antes do diálogo, mesmo que o novo pudesse receber. Se todos estão
  em outro nick, vale o aviso do mais novo. Também impedem a abertura um ticket fechado ou oculto,
  uma suíte rodando ou a falta de resultado para devolver.
- `Enter` relê a lista, os estados e os pendentes. Se algo mudou, o diálogo volta sem entregar.
  O tamanho do contexto só conta quando cruza o limite. A escolha permanece pelo ID ou na opção
  de abrir um novo. Se o escolhido saiu, volta a sugestão.

## Rodada desatualizada

- A rodada está desatualizada se o último pedido ao Review (abertura, entrega de suíte ou pedido
  de suíte) é mais novo que ela. Se o novo e todos os agentes aptos levam essa rodada, o nick
  pergunta `(s/N)` antes do diálogo. Caso contrário, pergunta só no `Enter` de quem a leva.
  O `s` mantém a escolha e qualquer outra tecla cancela.
- Se o pedido chega com a prévia aberta, ela volta com o aviso e pede outra confirmação.

## Mensagem

- O corpo é um só (`prompt::giveback_body`) na colagem, na retomada e no prompt novo: do Review, o
  caminho, as contagens e a lista de defeitos (até `GIVEBACK_DEFECTS_BYTES`), nunca o texto inteiro;
  da suíte, o resumo (`suite-resumo.md`). O que vem do projeto vai marcado como dado.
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
- Todos os Desenvolvimentos usam o mesmo código. Se outro está rodando aqui ou em outro nick,
  o diálogo avisa. A entrega não encerra nem arquiva os demais.
- A captura do código é síncrona: a tela pode parar por até 15 s.

A mensagem pede a correção de todas as ocorrências da mesma classe no código do ticket,
tanto no prompt novo quanto na colagem e na retomada.

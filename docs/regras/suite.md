# Suíte antes do Review

Vale para `nick/src/checks.rs`, `nick/src/db/checks.rs`, `nick/src/app/suite.rs` e
`nick/src/ui/suite.rs`: os comandos do projeto que o nick roda, sem IA, antes do Review, e o
resumo que o Review recebe.

## Definição

- `REVIEW_CHECKS` tem os comandos separados por `;`; cada um é o programa e os argumentos
  separados por espaço (`checks::parse`). Não há shell: aspas, `|`, `&&`, `$` e `*` chegam
  literais ao programa. Quem precisa de shell põe um script no projeto. Caractere de controle é
  recusado. Vazio desliga, e o fluxo do Review fica como sem a suíte.
- `REVIEW_CHECKS_TIMEOUT` é o prazo da suíte inteira, em minutos inteiros, pelo menos 1; vazio ou
  inválido vale 30 (o inválido, com aviso).
- `launcher::prepare_check` monta cada comando, com a mesma verificação de configuração e de jail
  de um agente: com a jail, atrás de `ai-jail <jail::options> --`; sem ela, direto, e o nó diz
  `[FORA DA JAIL]` em vermelho. Uma jail quebrada recusa a suíte; nunca há "seguir sem jail".
- O isolamento (`checks::JailPolicy`: jail ligada, clipboard, hosts e portas) é um só do começo
  ao fim: se a configuração mudou entre dois comandos, a suíte para com erro. Se a suíte ou o
  isolamento mudou entre a pergunta e a confirmação, nenhum comando roda.
- Numa nova rodada, a jail da suíte aparece separada da do agente: `suíte [FORA DA JAIL]` no
  rótulo, na borda do terminal e no painel da suíte.

## Execução e estados

- Todos os comandos rodam, em ordem, mesmo depois de uma falha. Só o prazo, o cancelamento e o
  erro do próprio nick param a suíte; os que faltavam ficam `NotRun`. Prazo e cancelamento são
  conferidos de novo logo antes de cada processo começar, e o motivo (`checks::Stop`) decide o
  resultado da suíte.
- `RunOutcome::Passed` exige todos os comandos `Passed` e a gravação de todos os resultados. Uma
  suíte que não rodou, travou, foi cancelada, deu erro ou foi interrompida nunca aparece como
  aprovada (teste por tabela de todos os estados).
- A suíte roda numa thread própria, que só manda `checks::Event`; quem grava no banco é a thread
  principal. Prazo e cancelamento matam o grupo de processos inteiro.
- Há no máximo uma suíte por projeto neste nick, sem bloquear os agentes do projeto. Com ela
  rodando, editar o ID do ticket e remover o projeto são recusados.
- "Interrompida" é a execução `running` no banco que este nick não está rodando, no nó da suíte ou
  no do agente (só a última rodada dele). O controle é em
  memória: a suíte de outro nick aberto ao mesmo tempo aparece aqui como interrompida
  (limitação).
- Sair do nick cancela as suítes e espera até `CHECKS_GRACE` pelo fim dos processos; a execução
  continua `running` e aparece como interrompida na próxima abertura. O panic também mata o grupo.

## Logs e resumo

- A saída completa de cada comando (stdout e stderr juntos) vai para
  `.nick/docs/<ID>/suite/<execução>-<n>.log`, criada só pelo `docs.rs`, inteira até 20 MiB
  (`LOG_CAP`). Acima disso, a marca do corte e o fim da saída substituem o final do arquivo, que
  continua com 20 MiB.
- Uma falha ao ler a saída ou ao gravar o log é erro da suíte, mesmo que o comando tenha passado.
- O log só é lido se for arquivo regular, sem seguir link e sem bloquear (um FIFO travaria a TUI).
- O resumo (`checks::summary`) tem cada comando com resultado e duração, o início, a branch e a
  versão do código e, de cada comando que não passou, o código de saída, as últimas 40 linhas e o
  caminho do log. As saídas dividem um orçamento de `SUMMARY_BYTES`; os controles são trocados, e
  o texto do projeto vai marcado como dado, não como instrução.
- A versão do código é a de `snapshot::code_version` (commit, branch, mudanças locais, árvore),
  tirada antes e conferida depois da suíte, de novo na confirmação da prévia (se o resultado
  mudou, a prévia volta atualizada antes de abrir) e na entrega. No painel, a última execução é
  conferida numa thread quando aparece e, passados 30 s, na próxima tecla. Se mudou, o resultado
  fica desatualizado no banco, no painel e no resumo. Sem git, ou se ele falhar, a versão é
  desconhecida e o resultado nunca é tratado como em dia. Uma branch que não é a do ticket gera
  aviso.

## Nó único

- A suíte e o Review são um nó só debaixo do ticket: antes do agente, `NodeId::ReviewChecks`
  (rodando, esperando a escolha, interrompida); aberto o agente, o nó dele. Numa nova rodada, o nó
  continua sendo o do agente, com o estado da suíte no rótulo.
- Com o foco na árvore, o painel do nó do agente mostra a suíte da rodada (comando atual, saída,
  resultado e teclas) no lugar do terminal ou dos dados dele (`App::round_panel`). `Enter` ou o
  atalho leva ao terminal do agente vivo, que nunca muda de tamanho; enquanto a suíte o cobre, a
  saída dele conta como a de um agente escondido.
- O painel nunca perde o essencial numa suíte longa: rodando, o estado, a jail, a venv, o comando atual
  e a saída têm lugar reservado, e só os últimos resultados que cabem aparecem, com a contagem dos
  outros. Terminada, o estado e as teclas ficam fixos, e `PgUp`/`PgDn` rolam erros, resultados e
  caminhos dos logs (fora da ajuda; o painel cita a tecla quando não cabe tudo). Título e nome do
  agente têm uma linha, cortada com `…`: nada de tamanho livre fica fixo.
- `g` e `s` num ticket com um nó pendente selecionam esse nó: não há uma segunda suíte.
- No fluxo do Review (só sessão nova), a pergunta "Rodar a suíte antes da IA?" vem antes do
  formulário; a prévia mostra um marcador no lugar do resultado e é confirmada antes de a suíte
  começar.
- Aprovada, a suíte segue sozinha (abre o Review ou cola a nova rodada) sem mudar o foco nem a
  seleção. Só o `g` do operador traz o foco.
- Sem aprovação, o nó espera: `g` segue para o Review com o resultado; `b` devolve ao Dev
  (`devolucao.md`) e só registra a decisão com a entrega feita; `x` descarta; `a` pede que o agente a
  rode (`suite-agente.md`).
- `x` pede `(s/N)`. Antes de o agente existir, a execução, os resultados e os logs são excluídos;
  numa nova rodada, a execução fica como cancelada e o agente não é tocado.
- `r` numa interrompida roda só a suíte de novo; a de uma rodada, para o mesmo agente (num agente
  parado, a retomada volta ao `r` depois do `x` ou do fim da suíte). Fechado o nick com a suíte
  terminada e o Review não aberto, o resultado fica no nó, e o `g` refaz o fluxo do Review com ele.
- Nada disso muda a etapa do ticket: ela só avança na abertura do agente (`etapas.md`).

## Nova rodada e entrega

- `s` num agente de Review roda a suíte e entrega o resultado a esse agente; `s` no ticket usa o
  último Review dele ou, sem nenhum, roda a suíte à parte.
- Agente vivo: a mensagem (`prompt::checks_round_message`) é colada no terminal, sem Enter (o
  motor pode estar no meio de um turno). Um terminal sem bracketed paste recusa a colagem: sem
  ele, cada quebra de linha valeria um Enter.
- Agente parado: o nó espera, também com a suíte aprovada, e só o `g` abre o `(s/N)` que retoma a
  conversa com a mensagem, com todas as recusas da retomada; com `N`, continua esperando. É uma
  decisão do operador (2026-12-29), que vale sobre o critério 12 do plano do NS-96: uma pergunta
  que abre sozinha receberia uma tecla destinada a outra coisa.
- O vínculo, a entrega e a decisão são gravados numa transação só (`record_opening`,
  `record_round`). Se o banco recusar, o nick guarda em memória que o Review já recebeu, e `g`,
  `b` ou `x` repetem só o registro, sem colar nem abrir de novo.
- Cada entrega (abertura ou rodada) grava uma linha em `check_deliveries`, base da comparação do
  `u` (`metricas.md`). A de rodada é gravada na colagem, mesmo que o operador não aperte Enter
  (limitação). Um template de variante sem `${CHECKS_BLOCK_REVIEW}` não recebe o resumo e não
  conta como entrega.

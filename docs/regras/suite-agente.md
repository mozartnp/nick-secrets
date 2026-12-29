# Suíte: a venv do projeto e o pedido ao agente

Vale para o que o `suite.md` não cobre em `nick/src/checks.rs`, `launcher::prepare_check`,
`nick/src/app/suite.rs` e `nick/src/prompt.rs`: a venv com que os comandos rodam e a suíte que
passa para o agente de Review (NS-109).

## Venv do projeto

- `checks::find_venv` escolhe a `.venv/` da raiz do projeto ou, sem ela, a `venv/`. Só conta uma
  pasta com `pyvenv.cfg` que, resolvidos os links, continua dentro do projeto. Uma venv que aponta
  para fora, ou um projeto com `:` no caminho, é o mesmo que não ter venv: o painel nunca diz que
  usou uma venv que não usou.
- `REVIEW_CHECKS_VENV_ENABLED` só desliga com `"false"`; ausente, vazia ou inválida mantém ligada.
- Com a venv, cada comando recebe `VIRTUAL_ENV` e um `PATH` que começa pelo `bin/` dela. Sem venv, o
  argv, o ambiente e o log são os de sempre.
- Antes de cada comando, confira de novo a venv escolhida. Se ela deixou de ser válida, pare com
  erro. Uma nova venv só entra na próxima suíte.
- O painel, a pergunta antes do Review, a primeira linha do log e o resumo dizem a pasta usada. A
  execução guarda a dela em `check_runs.venv`.

## Os dois PATHs

- A venv é código do projeto, e só pode rodar do lado de dentro da jail. Com a jail ligada, o `PATH`
  e o `VIRTUAL_ENV` da venv vão ao comando por `--env` (`jail::env_option`), nunca no ambiente do
  processo `ai-jail`.
- O que roda fora da jail (o próprio `ai-jail`, o `bwrap`, o `git` da versão do código) é procurado
  num `PATH` sem nenhuma pasta do projeto nem da venv (`paths::path_outside`), porque o nick pode ter
  sido aberto com a venv ativada. A lista que fica vazia vira `/usr/bin:/bin`.
- O próprio processo do ai-jail recebe o PATH filtrado também em `--version` e `-- true`, para
  que os auxiliares da verificação usem a mesma busca.
- Todo git da suíte passa por `Git::outside`: o começo e o fim da execução, a entrega
  (`App::suite_git`) e a comparação do painel (`main.rs`).
- Os testes com programas plantados (`checks.rs`, `app.rs` e `nick/tests/agent.rs`) provam isso. Um
  programa novo rodado pela suíte do lado de fora entra neles.
- Limitação: o `PATH` dos agentes não é filtrado. Com o nick aberto numa venv ativada, um `ai-jail`
  plantado nela rodaria fora da jail ao abrir um agente. É anterior ao NS-109 e pede um ticket
  próprio. Até lá, abra o nick fora da venv.

## O `a`: a suíte passa para o agente

- Serve para a suíte que não passou por causa do ambiente (dependência, serviço, rede). O agente de
  Review recebe o pedido de rodá-la, sem nenhuma palavra da falha, que pareceria defeito do código.
- O `a` vale numa suíte que falhou, travou, deu erro ou foi interrompida. Na aprovada é recusado, e a
  ajuda e o painel não o mostram (`Text::NotPassed`, `check_hint`).
- Ele segue o caminho do `g`, trocando o que vai (`Handover::Request` no lugar de `Result`): abre o
  Review já confirmado; sem um, passa pela prévia do Review; cola no terminal do agente vivo; retoma o
  parado depois do `(s/N)`.
- "Abrir sem a suíte" faz o mesmo pedido, sem execução ligada a ele.
- Os comandos são sempre os do `REVIEW_CHECKS` de agora. Com a chave vazia ou a configuração com erro,
  nada abre nem é gravado. Se mudaram depois da prévia, ela volta atualizada antes de abrir.
- O pedido mora no fluxo em andamento (`FlowChecks::ByAgent`) e some no Esc ou num fluxo novo: nunca
  vai para um agente aberto depois.

## O texto do pedido

- `prompt::agent_block` é o único texto, no prompt e na mensagem da rodada. Os comandos vão entre
  `<comandos_da_suite>`, como dados. Tabulações viram espaços, os demais controles
  viram `?`. Se houver uma das tags nos comandos, escape o bloco de dados com entidades XML e
  indique a decodificação única.
- Ele não cita a TDD (que pode estar desligada) nem a execução anterior, e manda: rodar tudo uma vez,
  no ambiente das instruções do projeto; guardar a saída em `.nick/docs/<ID>/suite-agente/` (a pasta
  `suite/` é do nick); pôr comando, resultado e duração no relatório; e, se não der para rodar, dizer
  o motivo, nunca que passou.

## Registro

- `record_request` grava numa transação só: na execução, quando há uma, o agente, a decisão e o
  `by_agent_at`; e uma linha em `check_requests`, só se o texto tinha o pedido (o template de uma
  variante pode não ter a variável). O `check_requests` sobrevive à exclusão do agente e é a base do
  grupo "suíte pelo agente" do `u` (`metricas.md`).
- Se o banco recusar, `a`, `g`, `b` ou `x` repetem só o registro. Sem execução não há onde repetir: a
  barra avisa que o Review abriu sem ele.
- Uma execução com `by_agent_at` foi julgada erro de ambiente: ela nunca é devolvida ao Dev. O NS-108,
  que devolve a última suíte que falhou, tem de deixá-la de fora, com teste.
- Limitação: o nick não prova que o agente rodou a suíte; o que fica gravado é o pedido.

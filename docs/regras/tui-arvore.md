# TUI: árvore, épicos, gata e letreiro

Vale para `nick/src/tree.rs`, `epics.rs`, `mascot.rs`, `marquee.rs` e o desenho da árvore e do
painel em `ui.rs`. Foco, teclas e colagem estão em `docs/regras/tui.md`.

## Árvore e painel

- A árvore é desenhada com o `List` do ratatui: sem trait nem widget genérico de árvore e sem
  crate de árvore.
- `App::refresh_tree` roda depois de cada tecla sem diálogo aberto e quando um agente abre ou
  termina: lê a disponibilidade dos projetos (do disco), os tickets de todos os projetos (só
  banco), os agentes dos tickets dos projetos abertos e dos que têm agente vivo, e o detalhe do
  ticket selecionado.
- Um projeto indisponível com agente vivo deste nick continua expansível e não é fechado: todo
  agente vivo continua alcançável.
- O painel direito é contextual (`ui::draw_node_panel`); com um agente vivo selecionado, mostra o
  agente (`draw_agent`). Mover a seleção para outro nó esconde o agente.
- O rodapé é por lugar (`ui::Place`), sempre com os filtros (`f`, `d`, `v`) antes de `· q sair`,
  e com `(N)` ou `(N, M com saída nova)` no `v` quando há agente vivo. Um agente marcado é
  sempre vivo: a marca toma o lugar do `● vivo`.
- Só as linhas do módulo e do projeto têm ícone (uma coluna) e nome em negrito; épico, ticket e
  agente não têm ícone, e o negrito é só no `[épico]`.
- A marca da etapa na árvore e o `Etapa atual:` do painel saem de uma função só
  (`stage_span`); o Concluído é sempre `[✓ Concluído]`, e uma chave desconhecida sai crua e sem
  cor.

## Ordem

- A ordenação fica só em `tree.rs`, na hora de achatar a árvore (`key_order`, `split_key`,
  `sorted_by_key`, `agents_of`), nunca no SQL nem nos `HashMap` do `App`: as listas do banco
  continuam com `ORDER BY id`.
- Tipos por nível: no projeto, os épicos e depois os tickets sem épico; no épico, os tickets e
  depois os agentes; no ticket, a suíte que espera um Review (`NodeId::ReviewChecks`) e depois os
  agentes. Aberto o Review, o nó vira o do agente e a seleção o acompanha (`suite.md`).
- Épicos e tickets: as chaves do Jira antes das provisórias (quem decide é o `is_provisional` do
  banco, nunca o formato da chave); Jira pelo prefixo em ordem alfabética sem diferenciar
  maiúscula (ASCII) e depois pelo número em ordem decrescente e numérica; uma chave sem número
  vem depois das numeradas do mesmo prefixo; no empate de número, o prefixo como foi escrito;
  provisórias do `id` maior para o menor; desempate final por `id` decrescente.
- `split_key` divide a chave no último `-`; só um sufixo não vazio, só com dígitos ASCII e que
  cabe em `u64` vira número; fora disso a chave inteira é o prefixo. A regra é total e nunca dá
  `panic`.
- Agentes: do `id` maior para o menor, em todo dono, estado e filtro. "Mais novo" é sempre o
  maior `id` (`created_at`/`opened_at` empatam: resolução de segundos).

## Épicos

- Os agentes de um épico são só de PO e de Tech Leader (`stages::EPIC_STAGES`, a fonte única);
  só o épico oferece o plano geral do PO.
- Um épico concluído tem todos os tickets concluídos, inclusive os ocultos: um ticket oculto e
  não concluído impede a conclusão; vazio não pode ser concluído.
- A reabertura automática é no código, nunca em gatilho, na mesma transação do escritor do
  ticket: só `insert_ticket_reopening`, `set_ticket_epic` (reabre só se o ticket movido não
  estiver concluído) e `change_ticket_stage` (épico lido no SQL, não no `Ticket` em memória)
  escrevem num ticket o que pode quebrar a regra, e cada um reabre o épico por
  `reopen_if_pending`. Um escritor novo de ticket segue o mesmo caminho (o estrutural cobra).
- Não reabrem: tirar o último ticket de um épico concluído, mover um ticket concluído para um
  épico concluído, ocultar ou restaurar um ticket, editar título ou ID.
- `set_ticket_epic` só põe um ticket num épico visível (`AND hidden_at IS NULL`).
- O épico mostra sempre o estado na árvore: `[aberto]` ou a marca de concluído.

## Gata Nick

- Sempre visível, sem opção de desligar; some só por falta de espaço: aparece se o interior da
  coluna tiver altura ≥ `MASCOT_ROWS + TREE_MIN_ROWS` (15 linhas) e largura ≥ `MASCOT_COLS` (17
  colunas). A regra não depende de quantos nós estão visíveis.
- Cada célula junta 2 pixels na vertical: os dois coloridos → `▀` com o de cima no `fg` e o de
  baixo no `bg`; só o de cima → `▀` só com `fg`; só o de baixo → `▄` só com `fg`; nenhum → a
  célula não é tocada.
- A animação só marca `dirty`; o desenho sai pelo `draw` de sempre, com o limite de um quadro a
  cada `FRAME`, sem `after_change` (não muda o tamanho de nenhum PTY). O modo `still` nunca pisca
  nem mia e não acorda o laço.
- Cores: truecolor ou a paleta de 256, resolvida uma vez (não a cada quadro). Só o `main.rs` lê
  o ambiente.

## Letreiro do nó selecionado

- O texto longo do nó selecionado rola numa janela de `disponível` colunas; um caractere largo
  cortado numa ponta vira espaço, para o texto não "pular". Com sobra 0, o `offset` é sempre 0 e
  não há prazo para acordar; o modo `still` nunca sai do `offset 0`.
- É só redesenho, sem `after_change`, com o limite de `FRAME` do laço. Toda tecla que muda a
  seleção marca `dirty`, e o primeiro quadro depois da troca já tem o `offset 0`.

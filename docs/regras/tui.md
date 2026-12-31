# TUI: foco, teclas e colagem

Vale para `nick/src/ui.rs`, `app.rs`, `bindings.rs`, `keys.rs`, `editor.rs` e `terminal.rs`. A
árvore, os épicos, a gata e o letreiro estão em `docs/regras/tui-arvore.md`.

## Foco

- O foco é de quem recebe as teclas, incluindo os diálogos: decide um ponto só do desenho,
  `ui::focused(app) -> Focused { Dialog, Terminal, List }`, nesta ordem (o diálogo aberto, senão
  o terminal do agente exibido, `App::on_terminal`, senão a lista). O `list_block` desenha a
  borda de foco só com `Focused::List`, e o `draw_agent` só com `Focused::Terminal`; o painel do
  nó nunca tem o foco. Fechado o diálogo, a regra de desenho devolve a borda a quem a tinha.
- O rodapé e as bordas usam a mesma `App::on_terminal`, então nunca divergem.
- A árvore e o painel ficam sempre lado a lado; sem agente, o foco está sempre na árvore (borda
  grossa ciano) e o painel fica `Plain` + DIM. Trocar o foco não redimensiona nada.
- O `border_style` do ratatui substitui o estilo (não sobra ciano por baixo; o teste cobra).
- Só o mouse fica ligado apenas com o foco no terminal do agente
  (`terminal::enter_mouse_mode`/`leave_mouse_mode`).

## Teclas

- Tecla nova da árvore, das Configurações ou do terminal do agente entra pela tabela
  `bindings::BINDINGS` (`nick/src/bindings.rs`), nunca por um `match key.code` num handler. A
  tabela é dado `const`, sem closures: `Binding { context, label, text, keys }`, uma linha por
  item da ajuda, com `keys` em pares `(KeyMatch, Command)`; `bindings::command(query, key,
  shortcut)` devolve a ação da primeira linha que casa.
- `Command` é um enum sem dados, uma variante por comportamento (quando muda com o tipo de nó, a
  variante é outra); `Command::ALL` lista todas.
- Precedência em `App::handle_key`: a soltura é ignorada; a captura do atalho pega tudo; o atalho
  reservado (`Query::Always`); com o foco no terminal, `Query::Terminal` e o resto vai ao
  programa por `keys::encode_key`; o Ctrl+C (`Query::List`) antes da normalização.
- Testes da tabela (no `bindings.rs`): cada tecla produz a sua ação em cada lugar do contexto;
  nenhuma tecla aparece duas vezes no mesmo lugar; todo `Command` está numa linha e
  `Command::ALL` está completo; toda linha tem rótulo; todo lugar da árvore tem ↑/↓, `←`, `f`,
  `d`, `v` e `q` na ajuda; nenhuma tecla é engolida por um contexto consultado antes (exceções
  na lista explícita do teste); os conjuntos de lugares escritos à mão são o que dizem.
- Fora da tabela, com o motivo: os diálogos (respostas a uma pergunta aberta), as teclas
  repassadas ao programa no terminal do agente, os dois avisos da ajuda do terminal
  (`TERMINAL_NOTES`), as recusas por estado dentro dos handlers e a dica do painel de um agente
  não vivo (`ui::agent_panel_hint`, coberta por
  `the_keys_of_the_agent_panel_are_the_ones_of_the_table`: uma dica nova que cite tecla entra
  nesse teste).
- Antes e depois de qualquer mudança de teclas, rode o retrato com o cwd em `nick/` e faça
  `diff` dos dois arquivos (tem de ser vazio, salvo o que a mudança quis mudar):

```
NICK_KEYS_SNAPSHOT=/caminho/antes.txt cargo test --lib snapshot_of_every_key_on_every_place -- --ignored
```

- As teclas da suíte antes do Review (`g`, `a`, `b`, `x`, `r` no nó; `s` no ticket e no agente de
  Review) têm lugares próprios por estado (`Place`): cada nó só mostra as que valem nele
  (`suite.md`). O `b` vale também no ticket e no agente de Review (`devolucao.md`); a ajuda de um
  agente só mostra `s` e `b` se ele for de Review.
- Atalho de letra não diferencia maiúscula de minúscula nas telas de lista, de escolha e de
  confirmação: `keys::shortcut_key(key)` é o ponto só, chamado uma vez em `App::handle_key`
  antes do `match self.dialog.take()`, a menos que o diálogo receba texto
  (`Dialog::takes_text`, com `match` exaustivo, sem `_`: um diálogo novo obriga a decidir). É só
  ASCII. Fora do `mod tests`, o `app.rs` não tem `Char('<maiúscula>')`.
- Não passam pela normalização: os campos de texto, o terminal do agente, a captura do atalho e
  o próprio atalho reservado, e as letras com Ctrl ou Alt.
- Nenhum atalho com `Shift+letra` diferente da letra nas telas de lista e de escolha: um atalho
  novo com Shift usa outra tecla (de função, com Ctrl ou Alt), nunca a maiúscula.

## Colagem e campos

- Fora de um campo de texto (a árvore, uma confirmação, uma lista de escolha, a captura do
  atalho, a prévia do prompt, um campo de editor), a colagem é descartada em silêncio: nunca é
  tratada como tecla, e não gera mensagem.
- Num campo de uma linha, a colagem vira uma linha e é acrescentada no fim do campo, onde o
  cursor sempre está, sem aparar nada (o envio apara as pontas, como no texto digitado).
- Campos longos são de editor; o campo de editor obrigatório recusa só o vazio (um texto só de
  espaços é aceito), e o opcional com o editor vazio não envia nada.

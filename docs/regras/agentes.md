# Agentes no painel

Vale para `nick/src/agents.rs`, `agent_session.rs`, `terminal.rs`, `launch.rs` e para o terminal
do agente na TUI. O argv de cada motor está em `docs/regras/claude.md` e `docs/regras/codex.md`;
o comando é montado só pelo launcher (`docs/regras/launcher.md`).

## Estados e sessões

- A fonte dos estados é o enum `AgentState` (`agents.rs`, com `key`/`from_key`): os métodos do
  `Db` usam `AgentState::...key()`, nunca um literal (o literal de uma migração publicada é a
  exceção). A coluna `state` fica sem `CHECK`.
- Cada `AgentSession` tem uma geração única (um `u64` de um `AtomicU64` global, nunca
  reutilizado), carregada em todo `AgentEvent`; `agent_session::event_session` só acha a sessão
  cujo id e geração batem.
- Cada sessão tem a sua thread leitora e a sua thread que colhe o filho: uma escondida que inunda
  a saída não trava (teste de PTY). Só o grupo de um filho ainda não colhido recebe sinal.
- Um agente já marcado com `● saída nova` não recalcula nada até ser visto, e o exibido nunca lê
  o `contents()` a cada `Output`.
- Só a cópia (OSC 52) do agente exibido vai para o terminal de fora; a de um escondido é
  descartada.
- Captura de mouse e bracketed paste ligam ao entrar na tela do agente e desligam ao sair; o
  `terminal::restore` desliga os dois sempre.

## Terminal do agente

- Com o foco no terminal, o nick descarta o Ctrl+Z, sem escrever nada no PTY, e a barra mostra
  `O Ctrl+Z não tem efeito dentro do nick.` (constante `CTRL_Z_IGNORED`, curta de propósito). A
  regra é fixa e não usa `Shortcut`. O `encode_key` não tem regra de atalho.
- Shift+Enter: o nick liga só a flag 1 do protocolo do kitty (`DISAMBIGUATE_ESCAPE_CODES`,
  `ESC[>1u`) quando o terminal suporta; no modo legado nada muda. O `Nick::spawn` dos testes
  responde sempre ao `ESC[c` com `ESC[?62c` (modo legado), cada pergunta uma vez.
- A ajuda com o foco no terminal é `{atalho} voltar à lista · Alt+Enter nova linha ·
  Shift+clique: copiar/colar`, numa linha que nunca quebra: com o atalho padrão, de 73 colunas em
  diante os três itens, de 44 a 72 os dois primeiros, de 21 a 43 só o primeiro, abaixo de 21 o
  primeiro com `…`; um item nunca sai cortado pela metade enquanto o primeiro couber.
- A reserva de linhas da ajuda é pelo maior texto de `HELP_STATES` e tem sempre uma linha ou
  mais: trocar o foco nunca redimensiona os PTYs.
- Depois de abrir o PTY, registre em `usage_agents` o modelo e o esforço enviados. O painel
  parado distingue o padrão do motor (vazio) de “sem registro” (NULL). Em `header_name`,
  acrescente ao nome, antes do título, só os campos definidos que couberem com o aviso
  completo de fora da jail. Use o mesmo limite dentro da jail para preservar a altura do
  terminal. Uma troca por `/model` não altera o registro.
- O cabeçalho é `<projeto> · <Etapa> · <ID> · <título> · na jail` ou `... · FORA DA JAIL: o
  agente roda direto no seu shell.`; só o aviso fora da jail fica em vermelho e negrito. O aviso
  nunca é cortado (quebra por palavra, até um terço do painel, e o terminal encolhe); o título
  nunca toma uma linha a mais. O desenho, o mouse e a abertura ou retomada usam o mesmo nome de
  cabeçalho (`panel_name`), com rótulo de variante, modelo e esforço. Só `terminal_in_panel`
  calcula o tamanho do PTY. Editar o título nunca manda SIGWINCH.

## Atalho reservado

- O atalho que alterna lista e terminal é configurável (Configurações, `t`); padrão
  `Shortcut::DEFAULT` (`Ctrl+\`). Só o `Press` alterna (um `Repeat` é engolido).
- Só `Ctrl`, `Alt` e `Shift` contam: uma tecla com `Super` nunca é atalho. Um `Ctrl+<símbolo>` com
  byte de controle vira o símbolo do byte; uma letra com `Ctrl`/`Alt` vira minúscula.
- No banco (`settings`, chave `reserved_shortcut`) o texto é minúsculo, com os modificadores na
  ordem `ctrl+alt+shift+`; `Shortcut::from_db` só aceita a forma que o `to_db` escreve. O padrão
  só existe no código: sem linha vale o padrão, e "voltar ao padrão" apaga a linha. Um valor
  inválido cai no padrão, com aviso na barra.
- A captura grava só quando a mesma tecla vem duas vezes (prova que o terminal a entrega ao
  nick); `Esc` cancela sem gravar e nunca pode ser atalho. Os atalhos do Claude Code ficam na
  constante comentada `CLAUDE_SHORTCUTS` (`keys.rs`), com a fonte e a data, e ela cresce quando o
  Claude Code ganhar atalhos.

## Ciclo de vida

- Encerrar um agente (`x`) só confirma com `s`/`S`; qualquer outra tecla cancela.
- A retomada (`r`) vale para agentes de qualquer etapa; o nome não muda (vale o `agents.name`).
  O modo vem da etapa gravada (o tipo não é gravado). A retomada segue sempre a cadeia
  `continued-in` da conversa, mesmo com conversa depois do registro.
- Vincular uma sessão existente (`g`) cria um agente novo: o `INSERT` nunca faz `UPDATE`, e
  nenhum agente existente tem a sessão trocada. O id tem de ser UUID minúsculo de 36 caracteres;
  o `cwd` da conversa precisa ser legível, e um formato novo é recusado, nunca aceito sem validar.
- Liberar ou prender a jail de um agente (`l` no nó dele) vale só para esse agente e só até ele
  fechar; nada é gravado, e os outros agentes do projeto nunca são tocados. Sempre com
  confirmação `(s/N)` de borda vermelha (`Dialog::touches_jail`, ao lado do
  `Dialog::irreversible`, que é só da remoção de projeto). Toda troca passa pela retomada; o
  parado sempre abre "liberar"; todas as recusas do `r` continuam valendo.
- Apagar um agente vale para vivo, parado ou arquivado, sempre com duas confirmações `(s/N)` de
  borda vermelha; a conversa do agente (`CLAUDE_CONFIG_DIR`/`~/.claude`, `CODEX_HOME`) não é
  tocada. O `delete_now` decide só pelo banco. Depois do `DELETE`, a trava é solta e o arquivo
  dela sai sempre, inclusive em erro.

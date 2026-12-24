# Launcher

Vale para `nick/src/launcher/` (`mod.rs`, `prompt_log.rs`).

- O launcher (`launcher::check`, `jira_url`, `jail_requirements`, `render`, `has_conversation`,
  `link_check`, `prepare` + `pty_command`) é chamado em processo pela TUI e devolve valores
  tipados, sem protocolo de texto.
- O que vem do ambiente (`HOME`, `CLAUDE_CONFIG_DIR`, `PLAYWRIGHT_BROWSERS_PATH`, `TMPDIR`,
  `PATH`) chega no `Host`, lido uma vez no `main.rs` (`Host::from_process`) e passado a cada
  função; os testes trocam o `PATH` com `Host::with_probe_path`.
- O projeto vem por parâmetro, sempre resolvido para o caminho físico. O launcher nunca lê nem
  muda o cwd do processo (`current_dir()`, `set_current_dir`; guarda estrutural).
- Só o `nick/src/launcher/` executa o comando de um agente: um único `CommandBuilder::new` em
  todo o `nick/src`, no `pty_command`, com o programa do comando preparado
  (`AgentCommand.program`, um campo próprio, nunca escrito no código e sem valor padrão, para
  nenhum caminho cair no agente fora da jail). Nenhum `Command::new`/`CommandBuilder::new` de
  `claude`, `codex` ou `ai-jail` fora das exceções estreitas de `src/jail/` e `src/codex/`, e
  nenhum `.exec(` (guarda `only_the_launcher_runs_the_command_of_an_agent`, com os controles
  positivos em `the_rules_of_the_launcher_see_what_they_forbid`).
- O PTY executa o argv direto, sem `bash` no meio; com a jail, o launcher acrescenta
  `ai-jail <jail::options> --` na frente. O ambiente do agente é o do nick, com o cwd e o `PWD`
  no projeto físico, `TERM=xterm-256color` e `COLORTERM=truecolor`.
- Cada recusa do `prepare` vem antes de qualquer gravação. O `prepare` chama
  `docs::prepare_nick_dir` (a árvore `.nick/` só é criada pelo `docs.rs`).
- O `launcher/mod.rs`, que recebe o projeto em toda função, não escreve nada. O
  `launcher/prompt_log.rs` só recebe a pasta dos logs (na pasta de estado, fora do projeto) e é
  a exceção de escrita (`PROJECT_WRITE_EXCEPTIONS`). O nome do log do prompt usa a hora local de
  propósito (decisão do NS-81; `.nick/HISTORY.md, NS-81`).

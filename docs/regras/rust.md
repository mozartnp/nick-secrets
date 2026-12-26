# Estrutura do crate `nick`

Vale para `nick/src/main.rs`, `lib.rs`, `exec.rs`, `deps.rs`, `version.rs`, `nick/build.rs` e a
estrutura do crate. As regras de código Rust estão no `QUALITY.md` (seção "Rust").

- O Rust fica só na casca `nick`, em `nick/` (pacote e binário `nick`), com `Cargo.lock`
  versionado (é binário) e `nick/target/` no `.gitignore`. Desde o NS-83 não há ferramenta em
  bash que o nick execute em uso real: o bash fica no instalador, no `tests/run_all.sh`, nas
  suítes e nos falsos dos testes.
- Só o `main.rs` lê o ambiente (`HOME`, `XDG_STATE_HOME`, `PATH`, cores...); as funções recebem os
  valores por parâmetro (`paths::state_dir(xdg, home)`, `Host::from_process`), e nenhum teste
  toca no `~/.local/state` real: os de integração rodam o binário com `env_clear` e um `HOME` e
  um `XDG_STATE_HOME` temporários. O `main.rs` só despacha.
- Tudo pela TUI, com duas exceções de linha de comando, despachadas em `handle_args` com a lógica
  na lib: `nick repeticao <projeto> [<caso>]` (`repeticao.md`) e `nick instructions validate
  [<projeto>]` (`padrao-instrucoes-validacao.md`). Uma exceção nova não muda o `--help`, o
  `--version` nem a mensagem de argumento desconhecido.
- Local do banco: `$XDG_STATE_HOME/nick/nick.db`, ou `$HOME/.local/state/nick/nick.db` quando
  `XDG_STATE_HOME` não está definida, está vazia ou é relativa (pela especificação XDG, um valor
  relativo é ignorado). Sem `HOME` e sem um `XDG_STATE_HOME` válido, o `nick` não abre a TUI:
  imprime o erro no stderr e sai com 1. O diretório nasce com `0700` (o banco pode ter caminhos
  de projetos de cliente).
- Cadastro de projetos só explícito: o cwd de onde o `nick` é aberto não influencia nada, menos o
  caminho relativo digitado, resolvido contra o cwd do processo (`projects::check`: aparar,
  expandir `~`, resolver, `canonicalize`, conferir pasta, UTF-8 e duplicata, e só então o
  `.nick/nick.conf`). Remover um projeto nunca toca nos arquivos dele.
- A disponibilidade de um projeto é calculada do disco ao entrar na tela e depois de cada ação,
  nunca guardada no banco.
- Como acrescentar um módulo: uma variante em `ModuleKind` (e em `ModuleKind::ALL`), uma migração
  nova que o insere em `modules` e um arquivo em `nick/src/modules/`. É um `enum` com `match`, e
  não um trait com objetos dinâmicos; um teste confere que o `enum` e a tabela `modules` têm os
  mesmos módulos.
- `sh` como programa só no `editor.rs` (`SHELL_RUNS`), e nenhum `bash` no código de produção. O
  editor roda como `sh -c '<editor> "$@"' <editor> <arquivo>`.
- Sem `setlocale` em `nick/src`.
- Escrita no projeto alvo só pelo `docs.rs` (a árvore `.nick/` inclusive); as exceções estão em
  `PROJECT_WRITE_EXCEPTIONS` (o log do prompt, na pasta de estado, e a pasta das regras do Codex,
  nunca num projeto), cada uma com controle positivo.
- Dependências: aviso ao abrir (`Deps::check`, que procura `claude`, `codex`, `ai-jail` e `bwrap`
  no `PATH`: arquivo regular com bit de execução, link seguido, entradas vazias ignoradas; sem
  `which` e sem crate). Faltando algo, a barra diz o quê; nada trava. Sem motor, abrir e retomar
  agente são recusados antes de chamar o launcher. Sem `ai-jail`/`bwrap`, o nick nunca desliga a
  jail: um projeto com `JAIL_ENABLED="true"` continua recebendo o erro da verificação.
- `nick/build.rs` exporta `NICK_GIT_COMMIT` (o `git rev-parse --short HEAD` do crate, ou
  `desconhecido`) sem nunca falhar o build.

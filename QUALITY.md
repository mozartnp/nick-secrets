# Qualidade de código

Leia este arquivo antes de escrever, mudar ou revisar código neste projeto. As regras gerais
valem para todo código; cada seção de stack vale para o código daquela stack.

## Regras gerais

- Antes de criar algo novo, procure o que já existe no projeto (código, dependências,
  convenções) e prefira reaproveitar ou estender; o código novo é escrito do jeito do código
  parecido que já existe.
- Mantenha o código DRY: cada regra ou conhecimento mora num lugar só. Antes de copiar um
  trecho, extraia o que é comum (função, constante, bloco), desde que o reuso seja real.
- Siga os princípios de Clean Code: nomes que dizem o que a coisa é; funções pequenas, com uma
  responsabilidade; sem código morto nem comentário que só repete o código; erros tratados de
  forma explícita, nunca engolidos.
- Sem valores mágicos: números e textos com significado (códigos, estados, permissões) viram
  uma constante ou um nome que diz a intenção.
- Entre uma solução esperta e uma legível, escolha a legível: explícito é melhor que
  implícito.

### Regras do projeto em toda stack

- Quando o existente quase serve, adapte-o dentro do escopo do ticket, sem mudar o
  comportamento do que já funciona; avise o analista antes de uma adaptação que o plano não
  previu.
- Código em inglês: identificadores, comentários, nomes de arquivo e de diretório internos, SQL e
  valores internos (ex: os tipos de agente `po`, `tech_leader`, `development`, `review`). Em
  PT-BR só o que o usuário vê: textos da TUI, mensagens de erro e de confirmação e o conteúdo dos
  templates de prompt.
- Comentários de documentação embrulhados em até 100 colunas. O `cargo fmt` não quebra
  comentário: confira com `awk 'length($0) > 100'` (conta bytes, então uma linha acentuada perto
  de 100 pode aparecer sem passar de 100 colunas).
- Não acrescente nem cobre docstring, comentário ou anotação de tipo em código que a tarefa não
  mudou.

## Ferramentas

- O `make test` (regra no `AGENTS.md`) roda o `cargo fmt --check`, o
  `cargo clippy --all-targets -- -D warnings` e o `cargo test` do crate `nick/`, o
  `shellcheck -x` nas suítes e a checagem das licenças com o `cargo-deny` na versão de
  `install/dev_deps.txt` (`make dev-deps` o instala). Os detalhes estão em
  `docs/regras/testes.md`.

## Rust

Vale para: `nick/src/`, `nick/tests/`, `nick/build.rs`.

- `cargo fmt` e `cargo clippy -- -D warnings` limpos.
- Erros com `Result` e `?`; nada de `unwrap`/`expect` fora de teste ou de invariante explicada:
  cada um fora de teste tem um comentário com a invariante (dívida: há os que ainda não têm).
- Nomes da RFC 430: `snake_case`, tipos em `CamelCase`, constantes em `SCREAMING_SNAKE_CASE`;
  conversões `as_`/`to_`/`into_` conforme o custo.
- Estados como `enum`, não como `bool` ou texto; `match` exaustivo; sem `_` em `match` sobre um
  `enum` do projeto (dívida: há braços `_ =>` sobre enums do projeto).
- Empreste em vez de clonar; parâmetros como `&str` e `&[T]`.
- Todo `unsafe` com um comentário `// SAFETY:`.
- Testes de unidade no módulo (`#[cfg(test)]`), de integração em `tests/`.
- Código só de teste num arquivo de `src/` fica depois de toda a produção.
- A estrutura do crate (quem lê o ambiente, quem escreve no projeto, quem executa comandos) está
  em `docs/regras/rust.md`.

Fonte: Rust API Guidelines (rust-lang.github.io/api-guidelines); The Rust Book, caps. 9 e 11
(doc.rust-lang.org); Clippy (rust-lang.github.io/rust-clippy).

## TUI com ratatui

Vale para: `nick/src/ui.rs`, `app.rs`, `tree.rs`, `bindings.rs`, `keys.rs`, `marquee.rs`,
`mascot.rs`, `editor.rs`, `terminal.rs`.

- Separe estado, atualização e desenho: o desenho só lê o estado; as teclas mudam o estado.
- Restaure o terminal sempre: modo raw e tela alternativa desfeitos na saída e no pânico
  (hook de pânico).
- Desenhe para qualquer tamanho: trate o redimensionamento, corte com reticências e nunca
  entre em pânico com área pequena.
- Não bloqueie o laço de eventos: trabalho demorado em outra thread ou com prazo.
- Informação nunca só por cor: marque também com texto ou símbolo.
- Teclas consistentes e mostradas na tela (barra de ajuda); `Esc` cancela.
- Teste a tela com o `TestBackend`, comparando o buffer.
- As regras próprias do nick (teclas, árvore, painel) estão em `docs/regras/tui.md` e
  `docs/regras/tui-arvore.md`.

Fonte: Ratatui docs: "The Elm Architecture", "Panic Hooks" e "Testing with TestBackend"
(ratatui.rs).

## Bash

Vale para: `tests/`, `install/`, `bin/tests/`, `nick/tests/*.sh`, todo `*.sh`.

- Comece com `#!/usr/bin/env bash` e `set -euo pipefail`. Exceção: uma biblioteca carregada com
  `source` (hoje só o `tests/assert.sh`) começa com `# shellcheck shell=bash` e não ativa o
  `set`: quem decide é o script que a carrega.
- Aspas em toda expansão (`"$var"`, `"$@"`); nunca interprete a saída de `ls`.
- `$(...)` em vez de crases; `local` nas variáveis de função.
- Nomes: `MAIUSCULO` para variáveis globais ou exportadas, `minusculo` para variáveis locais e
  nomes de função.
- Nunca deixe um `&&` solto no fim de uma função (`[ -z "$X" ] && X=...`): com `set -e`, o teste
  falso vira o código de saída da função e derruba o script. Use `if` ou `${VAR:-padrão}`.
- Funções pequenas e uma `main` no fim.
- Arquivo temporário com `mktemp`, limpo por `trap`.
- Erro vai para o stderr, com código de saída diferente de zero.
- `shellcheck -x` sem avisos. Um falso positivo intencional é suprimido com
  `# shellcheck disable=SCxxxx` e o motivo na mesma linha ou na de cima.

Fonte: Google Shell Style Guide (google.github.io/styleguide/shellguide.html); ShellCheck wiki
(shellcheck.net); manual do Bash, "The Set Builtin"
(www.gnu.org/software/bash/manual).

## Banco de dados

Vale para: `nick/src/db/`.

- Nunca monte SQL com texto do usuário: use parâmetros.
- Toda mudança de schema numa migração versionada, aplicada em ordem e testada; nunca edite
  uma migração já publicada: um erro se corrige com uma migração nova (`docs/regras/banco.md`).
- O que precisa ser atômico fica numa transação, e a transação é curta.
- Restrições no banco (chave estrangeira, `NOT NULL`, `UNIQUE`, `CHECK`), não só na aplicação.
- Índice nas colunas de filtro, junção e ordenação frequentes; meça com `EXPLAIN` antes de
  otimizar.
- Traga só as colunas e linhas necessárias; nada de uma consulta por item (N+1).
- Instantes em UTC; dinheiro em tipo decimal, nunca ponto flutuante. Exceção: o nome do log do
  prompt usa a hora local, de propósito (`docs/regras/launcher.md`).

Fonte: OWASP "SQL Injection Prevention Cheat Sheet" (cheatsheetseries.owasp.org); documentação
do PostgreSQL e do SQLite ("Constraints", "Indexes", "EXPLAIN").

## SQLite

Vale para: `nick/src/db/`.

- `PRAGMA foreign_keys = ON` em toda conexão: vem desligado.
- Com mais de um processo, `journal_mode = WAL` e `busy_timeout` (dívida: a TUI e o
  `nick repeticao` dividem o banco, e nenhuma conexão liga o WAL hoje; o `busy_timeout` já é
  definido).
- Escritas em lote numa transação explícita; ler e escrever de forma atômica com
  `BEGIN IMMEDIATE`.
- A versão do schema em `PRAGMA user_version`, com as migrações em ordem.
- Datas em texto ISO-8601 UTC.
- Quem só lê abre só leitura (`mode=ro`).

Fonte: SQLite docs: "Foreign Key Support", "Write-Ahead Logging", "PRAGMA Statements" e
"Isolation" (sqlite.org).

## Templates Markdown de prompt

Vale para: `auto_scrum/templates/*.md`, os blocos de `nick/src/prompt.rs` e
`nick/src/instructions/*.md`.

- Seja claro e direto: diga a tarefa, o contexto e o formato da saída; prefira "faça X" a uma
  lista só de proibições.
- Separe instrução de dado: o conteúdo variável (ticket, código, texto do usuário) vai entre
  delimitadores ou tags XML, e o texto diz que ele é dado, nunca instrução (dívida: os templates
  separam com `---` e "DADOS DE ENTRADA", mas nenhum diz que os dados não são instrução).
- Dê o motivo de uma regra que não é óbvia: o modelo generaliza melhor quando sabe o porquê.
- Exemplos curtos, variados e representativos quando o formato importa.
- Tarefa complexa vira passos ou prompts encadeados, cada um com uma saída que dá para conferir.
- Com documento longo, o documento vem antes e a pergunta, no fim. Exceção do projeto: os
  templates põem as instruções primeiro e os "DADOS DE ENTRADA" no fim (os dados costumam ser
  curtos, e os fixtures fixam essa ordem).
- Toda variável do template é preenchida: um marcador que sobra é erro, e um teste confere.
- Teste o template: compare o prompt montado com uma referência e reveja a diferença a cada
  mudança.
- Nada de segredo nem de dado pessoal no template.
- As regras próprias do nick (blocos compartilhados, variáveis, fixtures) estão em
  `docs/regras/prompts.md`.

Fonte: Anthropic, "Prompt engineering overview", "Be clear and direct", "Use XML tags to
structure your prompts", "Use examples" e "Long context prompting tips" (docs.claude.com);
OpenAI, "Prompt engineering" (platform.openai.com).

## Regras de permissão dos agentes

Vale para: `nick/src/claude/permissions.json`, `nick/src/codex/nick.rules`.

- Menor privilégio: libere só o que a tarefa precisa; o resto pede confirmação ou é negado.
- Negue o que nunca deve acontecer (ler segredos como `.env` e `~/.ssh`, `rm -rf`, `sudo`,
  `git push --force`) e peça confirmação para o que sai do projeto ou não se desfaz (commit,
  push, publicar).
- No Claude Code, `deny` vence `ask`, que vence `allow`: uma liberação ampla não abre exceção a
  uma negação.
- Regra por prefixo de comando não segura sozinha o que é crítico: o mesmo efeito sai por
  outro caminho (`sh -c`, outro interpretador, um script); junte com sandbox ou jail.
- No Codex, cada `prefix_rule` traz a justificativa e exemplos que devem casar (`match`) e que
  não devem (`not_match`), conferidos ao carregar as regras (dívida: no `nick.rules`, só uma
  `prefix_rule` tem `not_match`).
- As regras ficam versionadas. Exceção do projeto: as do Claude ficam em
  `nick/src/claude/permissions.json`, embutidas no binário e passadas com
  `claude --settings "<conteúdo>"`; o nick nunca cria nem altera o
  `<projeto>/.claude/settings.json` do projeto alvo (`docs/regras/claude.md`). O
  `<projeto>/.claude/settings.local.json` é pessoal e fica fora do git.
- Mudança nas permissões é mudança de segurança: passa pelo review.

Fonte: Claude Code docs, "Settings" e "Identity and Access Management" (code.claude.com);
Codex docs, "Rules" (developers.openai.com).

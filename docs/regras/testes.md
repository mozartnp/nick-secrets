# Testes

Vale para `tests/`, `bin/tests/`, `install/tests/`, `nick/tests/`, o `Makefile` e para quem
escreve ou roda um teste.

## `make test` e o runner

- `make test` na raiz roda todas as suítes do repositório. A lógica fica em `tests/run_all.sh`; o
  `Makefile` só o chama, com uma linha de receita por alvo (a suíte do runner confere isso por
  alvo). Numa receita de `make` (que roda em `/bin/sh`, com `$$` e `\`) o `shellcheck` não
  enxerga o código e as regras do Bash do `QUALITY.md` não valem; no script elas valem sem
  exceção.
- É suíte todo `test_*.sh` direto num diretório chamado `tests` (sem descer em subdiretórios
  dele), fora de diretórios ocultos (`.git/`, `.nick/`, `.claude/`, inclusive um `tests/` lá
  dentro). Não há lista de suítes nem de exclusões: uma suíte nova entra só por ter esse nome
  nesse lugar. O `tests/assert.sh` fica de fora por não casar com o padrão.
- O runner usa `find -prune` para os ocultos e, dentro de cada `tests/`, um glob `test_*.sh` com
  `[ -f ]`. Não use `find -path '*/tests/test_*.sh'`: o `*` do `-path` casa `/`, e
  um `tests/<pasta>/x.sh` entraria. A ordem é a do `LC_ALL=C sort -z`, e os caminhos aparecem
  relativos à raiz.
- As suítes rodam uma de cada vez, com o cwd na raiz (achada pelo `BASH_SOURCE`), cada uma com
  `bash <suíte>` (não `./`, que exigiria bit de execução), herdando o stdin.
- Nenhuma parada na primeira falha: todas rodam, e o resumo lista o caminho e o código de cada
  uma que falhou. Qualquer código ≠ 0 é falha; com falha o runner sai com 1.
- Nenhuma suíte achada é falha, com a mensagem no stderr, e o mesmo vale para uma busca
  incompleta (o `find` saiu com erro): aí nenhuma suíte roda. O código do `find` sai de
  `wait "$!"` depois do `mapfile ... < <(find_suites)`, porque o `set -e` não enxerga falha
  dentro de uma process substitution.
- `make` sem alvo roda o `test` (`.DEFAULT_GOAL := test`): rodar os testes não grava nada no
  repositório, e `make` sem alvo nunca instala nem desinstala nada. A suíte do instalador
  confere que `make -n` sem alvo é o runner. `test` é `.PHONY`, e o `.NOTPARALLEL:` é garantia
  explícita para quando o alvo for dividido.
- O `make test` exige o `cargo`: `nick/tests/test_cargo.sh` roda `cargo fmt --check`,
  `cargo clippy --all-targets -- -D warnings` e `cargo test` com o cwd no crate; sem `cargo` no
  PATH, falha dizendo o que instalar, em vez de passar sem testar.
- O `make test` exige o `cargo-deny` na versão de `install/dev_deps.txt`:
  `nick/tests/test_licenses.sh` roda `cargo deny --locked check licenses`; sem ele, ou noutra
  versão, falha mandando rodar `make dev-deps`, em vez de pular a checagem.
- As suítes-guarda das ferramentas nunca rodam a ferramenta real: `tests/test_cargo_suite.sh`
  usa um `cargo` falso, e as do instalador e do `make dev-deps`, um `cargo` falso num PATH
  mínimo.
- A suíte do runner (`tests/test_run_all.sh`) nunca roda o `make test` real (seria recursão):
  cada caso monta no `TEST_TMP` um repositório de mentira com cópias do `Makefile` e do
  `tests/run_all.sh` e suítes falsas sem bit de execução que gravam o próprio caminho num log.
- Todo `make` dos casos dessa suíte roda com `env -u MAKEFLAGS -u MFLAGS -u MAKELEVEL`: dentro de
  um `make -j4 test` ela herdaria o `-j` e o jobserver. A serialidade do `-j4` é provada com uma
  trava (`mkdir`) nas suítes falsas, e cada caso de exclusão ou proteção tem controle positivo.

## Cópia de sabotagem

A regra (só numa cópia nova fora do repositório, `cd` no mesmo comando, sem apagar, conferir
com `git status --short --ignored`) está no `AGENTS.md`. Aqui, o que a cópia leva:

- Caminhos a partir da raiz, na mesma estrutura: `Makefile`, `tests/`, `install/` (o instalador
  e a suíte dele), `auto_scrum/templates/` (o binário embute os templates com `include_bytes!`;
  sem eles o `cargo build` falha), `bin/` (os fixtures `bin/tests/fixtures/`, lidos pelos
  testes Rust), `README.md`, `FAQ.md` e `docs/` (lidos por `nick/tests/agent.rs` e por
  `tests/test_legacy_refs.sh`), `LICENSE` (lido pelo estrutural do hash de
  `tests/test_licenses_suite.sh`), `.gitignore` (lido por `tests/test_gitignore.sh`) e `nick/`
  sem `nick/target/`, com um `git init` na cópia. Não leva a `.nick/`.
- O cargo da cópia usa um target dentro do mesmo diretório (ex:
  `CARGO_TARGET_DIR="$copia/target-cargo"`), para tudo ficar num caminho só (com jail, o `/tmp`
  é `tmpfs` e ocupa RAM até a sessão acabar).
- Ao restaurar um arquivo sabotado, dê `touch` nele: o `.orig` guardado com `cp` tem mtime mais
  antigo que o build sabotado, e o cargo não recompila (o controle "sem sabotagem" passaria a
  falhar por engano).
- Reveja a regra da cópia quando o ai-jail mudar de versão (subir o `VERSION_MIN` ou sair da
  série 3.x, em `nick/src/jail/mod.rs`): ela conta com o `tmpfs` privado em `/tmp` da jail, que
  some com a sessão; sem ele, as cópias se acumulam no host sem ninguém notar.

## Testes no PTY

- Nos testes no PTY, depois de um `ESC` (ou de uma tecla que troca de tela), espere um texto que
  só exista no estado seguinte (o rodapé da tela nova, `wait_for_flat`), e não um que as duas
  telas mostrem: senão o teste segue antes da troca e falha por acaso.
- Depois de retomar um agente, o "terminou." da barra pode ser o do agente anterior: espere o
  estado `stopped` no banco (`World::agents`) antes de mandar uma tecla da lista.
- A tela do PTY vai até o último quadro completo (`frames::complete_len`). Use o parser de
  `Nick`, nunca monte outro `vt100` com a saída bruta. Em cada condição, leia a tela uma só vez.
- Num diálogo com opções, ande com `Nick::choose_in_dialog`. Uma mudança em outra parte da
  tela não garante que a seleção mudou. Espere o texto desejado com `wait_for_flat`.
- Para conferir na tela o texto de um programa falso que termina sozinho, passe `FAKE_HOLD`
  com o caminho de `World::hold_path`, espere o texto, chame `release_fake` e espere o fim.
  Dois agentes que esperam ao mesmo tempo precisam de caminhos distintos.
- Quem segura uma trava para o teste avisa quando já a tomou e é o único dono do descritor.
  Nenhum filho pode conservar uma cópia depois que o teste mata e colhe o dono.

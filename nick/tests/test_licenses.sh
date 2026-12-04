#!/usr/bin/env bash
#
# test_licenses: the license check of the dependencies of the nick shell (the crate nick/,
# NS-74), found by tests/run_all.sh (make test) because of its name and place. With the cwd at
# the crate, it runs cargo deny --locked check licenses, which compares the license of every
# dependency in Cargo.lock with the allow list of nick/deny.toml. So make test needs cargo and
# cargo-deny, in the version pinned in install/dev_deps.txt (the single source of it; make
# dev-deps installs it): without them, or with another version, the suite fails with a clear
# message instead of skipping the check. Its guard suite is tests/test_licenses_suite.sh.
set -euo pipefail

CRATE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DEV_DEPS_FILE="$CRATE_DIR/../install/dev_deps.txt"

main() {
  local pinned installed
  if ! command -v cargo > /dev/null 2>&1; then
    echo "Erro: o cargo não foi encontrado no PATH. A suíte Rust do nick (nick/) precisa dele: instale o Rust (rustup) e rode de novo." >&2
    exit 1
  fi
  if ! command -v cargo-deny > /dev/null 2>&1; then
    echo 'Erro: o cargo-deny não foi encontrado no PATH. A checagem das licenças das dependências do nick (nick/deny.toml) precisa dele: rode "make dev-deps" na raiz do repositório e rode de novo.' >&2
    exit 1
  fi
  # The first "cargo-deny <version>" line of the list; empty if the list is missing (the awk
  # error is replaced by the message below) or has no such line.
  pinned="$(awk '$1 == "cargo-deny" { print $2; exit }' "$DEV_DEPS_FILE" 2> /dev/null || true)"
  if [ -z "$pinned" ]; then
    echo 'Erro: o install/dev_deps.txt não existe ou não fixa a versão do cargo-deny (uma linha "cargo-deny <versão>"): confira a lista na raiz do repositório e rode de novo.' >&2
    exit 1
  fi
  # "cargo-deny <version>": the version is the 2nd field.
  installed="$(cargo-deny --version 2> /dev/null | awk 'NR == 1 { print $2 }' || true)"
  if [ "$installed" != "$pinned" ]; then
    echo "Erro: o cargo-deny instalado é o ${installed:-desconhecido}, e o projeto fixa o $pinned (install/dev_deps.txt): rode \"make dev-deps\" na raiz do repositório e rode de novo." >&2
    exit 1
  fi
  cd "$CRATE_DIR"
  echo "== cargo deny --locked check licenses =="
  if ! cargo deny --locked check licenses; then
    echo "Erro: alguma dependência do nick tem licença fora da lista aceita (nick/deny.toml). O pacote e a licença estão na saída do cargo-deny acima." >&2
    exit 1
  fi
}

main "$@"

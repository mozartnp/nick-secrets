#!/usr/bin/env bash
#
# dev_deps: installs the development tools of the nick (make dev-deps, NS-74) from the list
# install/dev_deps.txt (or the file in NICK_DEV_DEPS_FILE), one "<crate> <version>" per line.
# The whole list is validated before anything is installed. A tool already answering
# --version with the pinned version is not reinstalled; the others get
# cargo install --locked <crate>@<version>. Every tool is tried even if one fails, and at the
# end the script exits with 1 listing the ones that failed (the summary style of
# tests/run_all.sh). It never calls sudo and never writes in the repository: cargo install
# writes in ~/.cargo/bin. Its suite is install/tests/test_dev_deps.sh.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DEV_DEPS_FILE="${NICK_DEV_DEPS_FILE:-$ROOT_DIR/install/dev_deps.txt}"

# Filled by read_list: the crate and the version of each tool, in the order of the list.
CRATES=()
VERSIONS=()

# read_list: validates the whole list and fills CRATES and VERSIONS. Exits with 1 at a
# malformed line (not exactly two fields) or at a repeated crate (the other readers of the list,
# like nick/tests/test_licenses.sh, take the first line of a crate), before anything is
# installed.
read_list() {
  local line line_no=0 fields
  local -A first_line=()
  if [ ! -f "$DEV_DEPS_FILE" ]; then
    echo "Erro: a lista das ferramentas de desenvolvimento não foi encontrada: $DEV_DEPS_FILE." >&2
    exit 1
  fi
  while IFS= read -r line || [ -n "$line" ]; do
    line_no=$((line_no + 1))
    read -r -a fields <<< "$line"
    if [ "${#fields[@]}" -eq 0 ]; then
      continue
    fi
    case "${fields[0]}" in
      '#'*) continue ;;
    esac
    if [ "${#fields[@]}" -ne 2 ]; then
      echo "Erro: $DEV_DEPS_FILE, linha $line_no: esperado \"<crate> <versão>\", obtido \"$line\". Nada foi instalado." >&2
      exit 1
    fi
    if [ -n "${first_line[${fields[0]}]:-}" ]; then
      echo "Erro: $DEV_DEPS_FILE, linha $line_no: o crate \"${fields[0]}\" já aparece na linha ${first_line[${fields[0]}]}. Nada foi instalado." >&2
      exit 1
    fi
    first_line[${fields[0]}]="$line_no"
    CRATES+=("${fields[0]}")
    VERSIONS+=("${fields[1]}")
  done < "$DEV_DEPS_FILE"
}

# installed_version <crate>: the first line of "<crate> --version", or empty if the tool isn't
# in the PATH or fails.
installed_version() {
  local crate="$1" output=""
  if command -v "$crate" > /dev/null 2>&1; then
    output="$("$crate" --version 2> /dev/null || true)"
  fi
  echo "${output%%$'\n'*}"
}

main() {
  local failed=() i crate version installed
  if ! command -v cargo > /dev/null 2>&1; then
    echo "Erro: o cargo não foi encontrado no PATH. O make dev-deps precisa dele para instalar as ferramentas de desenvolvimento do nick (install/dev_deps.txt): instale o Rust (rustup) e rode de novo." >&2
    exit 1
  fi
  read_list

  for i in "${!CRATES[@]}"; do
    crate="${CRATES[$i]}"
    version="${VERSIONS[$i]}"
    installed="$(installed_version "$crate")"
    if [ "$installed" = "$crate $version" ]; then
      echo "$crate $version já está instalado."
      continue
    fi
    echo "== cargo install --locked $crate@$version =="
    if ! cargo install --locked "$crate@$version"; then
      failed+=("$crate $version")
    fi
    echo
  done

  if [ "${#failed[@]}" -gt 0 ]; then
    echo "${#failed[@]} de ${#CRATES[@]} ferramentas falharam:"
    printf '  - %s\n' "${failed[@]}"
    exit 1
  fi
  echo "Todas as ferramentas de desenvolvimento estão instaladas."
}

main "$@"

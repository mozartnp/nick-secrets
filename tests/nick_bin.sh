# shellcheck shell=bash
#
# nick_bin.sh: the helper that gives the bash test suites the nick binary of this checkout
# (NS-77): since then bin/nick-agent reads the project config through the binary
# (`nick __bridge config ...`, lib/config/bridge.sh), so the suites that run the launcher or the
# bridge need it. A test library, loaded with source (not a suite: its name doesn't start with
# test_): no shebang, no executable bit, no set of its own, no exit, source nor eval. Guarded by
# tests/test_parity_tool.sh.
#
#   nick_test_bin
#       builds the binary (cargo build --quiet, incremental, with the manifest of this checkout:
#       the cwd doesn't matter, and a CARGO_TARGET_DIR of the environment is followed) and prints
#       its absolute path on stdout. Call it once per suite and keep the path: every case of the
#       suite uses the same build. Without cargo in the PATH, the message of
#       nick/tests/test_cargo.sh on stderr and return 1; a build that fails returns 1 with the
#       errors of cargo on stderr.

# nick_test_bin: see the header.
nick_test_bin() {
  local root json line exe=""
  root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." > /dev/null && pwd)"
  if ! command -v cargo > /dev/null 2>&1; then
    echo "Erro: o cargo não foi encontrado no PATH. A suíte Rust do nick (nick/) precisa dele: instale o Rust (rustup) e rode de novo." >&2
    return 1
  fi
  # The JSON messages give the path of the executable wherever the target dir is.
  json="$(cargo build --quiet --message-format=json-render-diagnostics --manifest-path "$root/nick/Cargo.toml")" || return 1
  while IFS= read -r line; do
    case "$line" in
      *'"reason":"compiler-artifact"'*'"executable":"'*/nick'"'*)
        exe="${line##*\"executable\":\"}"
        exe="${exe%%\"*}"
        ;;
    esac
  done <<< "$json"
  if [ -z "$exe" ] || [ ! -x "$exe" ]; then
    echo "Erro: o cargo build não deu o binário nick." >&2
    return 1
  fi
  printf '%s\n' "$exe"
}

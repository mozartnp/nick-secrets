#!/usr/bin/env bash
#
# test_legacy_refs: guarda de referências mortas (NS-75). O auto_scrum.sh e o modo
# --requisitos-jail dele saíram do repositório; nenhum documento ou código que continua valendo
# pode citá-los. A varredura cobre README.md, INSTALL.md, Makefile, lib/, bin/, install/ e
# nick/src/, com as subpastas de teste (lib/tests/, bin/tests/, install/tests/). Ficam de fora o
# ABOUT.md (histórico), a .nick/ (configuração e docs dos tickets) e o nick/target/ (build). Esta
# suíte mora em tests/ da raiz, a única pasta de suíte fora da varredura, então pode citar as
# strings proibidas sem acusar a si mesma. A varredura recebe a raiz por parâmetro
# (legacy_refs_scan), e o controle positivo a roda contra uma cópia montada num mktemp -d, com
# arquivos plantados. Achada pelo tests/run_all.sh (make test) sozinha.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

failures=0

# Diretório-base temporário único da suíte: nada é escrito dentro do repositório.
TEST_TMP="$(mktemp -d)"
trap 'rm -rf "$TEST_TMP"' EXIT

# shellcheck source=SCRIPTDIR/../lib/tests/assert.sh
source "$ROOT_DIR/lib/tests/assert.sh"

# As strings proibidas.
LEGACY_REFS=(auto_scrum.sh --requisitos-jail)
# O escopo, relativo à raiz: arquivos e pastas (as pastas com tudo o que há dentro).
LEGACY_SCOPE=(README.md INSTALL.md Makefile lib bin install nick/src)

# legacy_refs_scan <root>: imprime, uma por linha (<caminho relativo>:<linha>:<texto>), cada
# citação de uma string proibida no escopo de <root>. Sem nenhuma, não imprime nada. Um item do
# escopo que não existe em <root> é pulado (a cópia do controle positivo não tem todos).
legacy_refs_scan() {
  local root="$1" item ref args=()
  for ref in "${LEGACY_REFS[@]}"; do
    args+=(-e "$ref")
  done
  for item in "${LEGACY_SCOPE[@]}"; do
    [ -e "$root/$item" ] || continue
    (cd "$root" && grep -rnHIF "${args[@]}" -- "$item") || true
  done
}

echo "== referências mortas: nada no escopo cita o auto_scrum.sh nem o --requisitos-jail =="
for scope_item in "${LEGACY_SCOPE[@]}"; do
  assert_exists "$ROOT_DIR/$scope_item" "guarda: $scope_item existe (a varredura não pula nada do repositório)"
done
assert_eq "" "$(legacy_refs_scan "$ROOT_DIR")" "nenhuma citação de ${LEGACY_REFS[*]} em ${LEGACY_SCOPE[*]}"

echo
echo "== controle positivo: uma cópia com arquivos plantados faz a guarda acusar =="
copy="$TEST_TMP/copy"
mkdir -p "$copy/lib/config" "$copy/lib/tests" "$copy/bin/tests" "$copy/install/tests" "$copy/nick/src" \
  "$copy/nick/target" "$copy/.nick/docs" "$copy/tests"
: > "$copy/README.md"
: > "$copy/INSTALL.md"
: > "$copy/Makefile"
assert_eq "" "$(legacy_refs_scan "$copy")" "controle: a cópia sem nada plantado está limpa"
printf '%s\n' '# rode o auto_scrum.sh' > "$copy/lib/config/keys.sh"
printf '%s\n' 'x' 'veja auto_scrum.sh --requisitos-jail' > "$copy/bin/tests/test_x.sh"
printf '%s\n' '// o auto_scrum.sh fazia isso' > "$copy/nick/src/a.rs"
printf '%s\n' 'Rode --requisitos-jail.' > "$copy/INSTALL.md"
printf '%s\n' 'auto_scrum.sh' > "$copy/install/tests/test_y.sh"
printf '%s\n' 'test: auto_scrum.sh' > "$copy/Makefile"
printf '%s\n' 'auto_scrum.sh' > "$copy/README.md"
printf '%s\n' 'auto_scrum.sh' > "$copy/lib/tests/test_z.sh"
# Fora do escopo: nenhum destes pode aparecer.
printf '%s\n' 'auto_scrum.sh --requisitos-jail' > "$copy/ABOUT.md"
printf '%s\n' 'auto_scrum.sh' > "$copy/.nick/docs/plan.md"
printf '%s\n' 'auto_scrum.sh' > "$copy/nick/target/build.rs"
printf '%s\n' 'auto_scrum.sh' > "$copy/tests/test_legacy_refs.sh"
planted="$(legacy_refs_scan "$copy")"
for planted_line in "lib/config/keys.sh:1:# rode o auto_scrum.sh" "bin/tests/test_x.sh:2:veja auto_scrum.sh --requisitos-jail" \
  "nick/src/a.rs:1:// o auto_scrum.sh fazia isso" "INSTALL.md:1:Rode --requisitos-jail." "install/tests/test_y.sh:1:auto_scrum.sh" \
  "Makefile:1:test: auto_scrum.sh" "README.md:1:auto_scrum.sh" "lib/tests/test_z.sh:1:auto_scrum.sh"; do
  assert_contains "$planted" "$planted_line" "controle: a guarda acusa $planted_line"
done
assert_eq "8" "$(grep -c . <<< "$planted" || true)" "controle: oito citações, uma por arquivo plantado no escopo"
for outside in ABOUT.md .nick/ nick/target/ tests/; do
  assert_eq "" "$(grep -F -- "$outside" <<< "$planted" | grep -vE '^(lib|bin|install)/tests/' || true)" "controle: $outside fica fora da varredura"
done

echo
echo "== shellcheck -x nesta suíte =="
if command -v shellcheck > /dev/null 2>&1; then
  sc_rc=0
  sc_out="$(shellcheck -x "$SCRIPT_DIR/test_legacy_refs.sh" 2>&1)" || sc_rc=$?
  assert_eq "0" "$sc_rc" "shellcheck -x limpo: test_legacy_refs.sh${sc_out:+ — $sc_out}"
else
  echo "  PULADO: shellcheck não instalado"
fi

echo
if [ "$failures" -gt 0 ]; then
  echo "$failures teste(s) falharam."
  exit 1
fi
echo "Todos os testes passaram."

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
# NS-78: o auto_scrum/prompt.sh e o envsubst também saíram, mas só são proibidos nos documentos e
# no Makefile (o que o usuário lê e roda): no código e nos testes, os dois nomes aparecem como
# histórico ("no lugar do antigo prompt.sh"), na doc técnica da substituição (nick/src/prompt.rs
# repete o envsubst) e em testes que precisam do nome (a reinstalação por cima de uma instalação
# antiga, as guardas estruturais), e o código já é guardado pelas guardas estruturais (decisão do
# analista, ABOUT.md).
# NS-79: a lib/claude/ (claude.sh e permissions.json) saiu, com o mesmo critério do NS-78: as regras
# moram em nick/src/claude/, e os documentos e o Makefile não podem mais citar a lib/claude nem o
# claude.sh. No código e nos testes o nome aparece como histórico e nas guardas.
# NS-80: a lib/jail/ (jail.sh e allow_hosts.txt) saiu, com o mesmo critério: a jail mora em
# nick/src/jail/, e os documentos e o Makefile não podem mais citar a lib/jail nem o jail.sh.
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

# As strings proibidas só nos documentos (NS-78, NS-79 com a lib/claude, NS-80 com a lib/jail,
# NS-81 com o bin/nick-agent e a ponte e NS-82 com o bin/nick-init) e o escopo delas.
DOC_REFS=(prompt.sh envsubst lib/claude claude.sh lib/jail jail.sh nick-agent __bridge nick-init)
DOC_SCOPE=(README.md INSTALL.md Makefile)

# refs_scan <root> <refs...> -- <scope...>: imprime, uma por linha (<caminho relativo>:<linha>:
# <texto>), cada citação de uma das <refs> em <scope> de <root>. Sem nenhuma, não imprime nada. Um
# item do escopo que não existe em <root> é pulado (a cópia do controle positivo não tem todos).
refs_scan() {
  local root="$1" item args=()
  shift
  while [ "$1" != "--" ]; do
    args+=(-e "$1")
    shift
  done
  shift
  for item in "$@"; do
    [ -e "$root/$item" ] || continue
    (cd "$root" && grep -rnHIF "${args[@]}" -- "$item") || true
  done
}

# legacy_refs_scan <root>: refs_scan das LEGACY_REFS no LEGACY_SCOPE.
legacy_refs_scan() {
  refs_scan "$1" "${LEGACY_REFS[@]}" -- "${LEGACY_SCOPE[@]}"
}

# doc_refs_scan <root>: refs_scan das DOC_REFS no DOC_SCOPE (NS-78).
doc_refs_scan() {
  refs_scan "$1" "${DOC_REFS[@]}" -- "${DOC_SCOPE[@]}"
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
echo "== NS-78 a NS-82: os documentos e o Makefile não citam o prompt.sh, o envsubst, a lib/claude, o claude.sh, a lib/jail, o jail.sh, o nick-agent, a ponte nem o nick-init =="
for scope_item in "${DOC_SCOPE[@]}"; do
  assert_exists "$ROOT_DIR/$scope_item" "guarda: $scope_item existe"
done
assert_eq "" "$(doc_refs_scan "$ROOT_DIR")" "nenhuma citação de ${DOC_REFS[*]} em ${DOC_SCOPE[*]}"
# Controle positivo: numa cópia, os documentos plantados são acusados, e o código e os testes não.
doc_copy="$TEST_TMP/doc_copy"
mkdir -p "$doc_copy/nick/src" "$doc_copy/bin/tests"
: > "$doc_copy/Makefile"
printf '%s\n' 'Requer o envsubst.' 'o nick chama o nick __bridge' > "$doc_copy/INSTALL.md"
printf '%s\n' 'x' 'monta pelo auto_scrum/prompt.sh' 'as regras ficam em lib/claude/permissions.json' 'a lista padrão fica em lib/jail/allow_hosts.txt' 'o launcher é o bin/nick-agent' 'crie a configuração com o bin/nick-init' > "$doc_copy/README.md"
printf '%s\n' 'test: bash auto_scrum/prompt.sh' > "$doc_copy/Makefile"
printf '%s\n' '// repete o envsubst' > "$doc_copy/nick/src/prompt.rs"
printf '%s\n' 'echo auto_scrum/prompt.sh' 'source lib/claude/claude.sh' 'source lib/jail/jail.sh' 'bin/nick-agent __bridge' 'bin/nick-init' > "$doc_copy/bin/tests/test_x.sh"
doc_planted="$(doc_refs_scan "$doc_copy")"
for planted_line in "INSTALL.md:1:Requer o envsubst." "README.md:2:monta pelo auto_scrum/prompt.sh" "README.md:3:as regras ficam em lib/claude/permissions.json" "README.md:4:a lista padrão fica em lib/jail/allow_hosts.txt" "README.md:5:o launcher é o bin/nick-agent" "README.md:6:crie a configuração com o bin/nick-init" "INSTALL.md:2:o nick chama o nick __bridge" "Makefile:1:test: bash auto_scrum/prompt.sh"; do
  assert_contains "$doc_planted" "$planted_line" "controle: a guarda dos documentos acusa $planted_line"
done
assert_eq "8" "$(grep -c . <<< "$doc_planted" || true)" "controle: oito citações; o nick/src/ e o bin/tests/ ficam fora desta guarda"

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

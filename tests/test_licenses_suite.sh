#!/usr/bin/env bash
#
# test_licenses_suite: testes em bash puro (sem framework) da licença do nick (NS-74): os
# arquivos da licença (LICENSE, nick/Cargo.toml, README.md e INSTALL.md), a suíte que confere
# as licenças das dependências do crate nick/ (nick/tests/test_licenses.sh) e a lista de
# licenças aceitas (nick/deny.toml). Duas partes:
# - Parte A: a suíte com ferramentas falsas (nunca roda o cargo nem o cargo-deny reais; mesmo
#   esqueleto de tests/test_cargo_suite.sh): um cargo falso que grava "<argv>|<cwd>" e falha
#   com FAKE_CARGO_FAIL=deny, e um cargo-deny falso que responde ao --version com a versão de
#   FAKE_DENY_VERSION;
# - Parte B: o cargo-deny real, com uma cópia do nick/deny.toml, contra crates de mentira no
#   TEST_TMP (uma dependência por caminho, nenhuma de registro: roda offline). Sem o cargo-deny
#   na versão fixada em install/dev_deps.txt, a Parte B falha (não pula).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
CRATE_DIR="$ROOT_DIR/nick"
LICENSES_SUITE="$CRATE_DIR/tests/test_licenses.sh"
DENY_TOML="$CRATE_DIR/deny.toml"
DEV_DEPS_TXT="$ROOT_DIR/install/dev_deps.txt"
# The sha256sum of the official GPL-3.0 text of the FSF (https://www.gnu.org/licenses/gpl-3.0.txt).
GPL3_SHA256="3972dc9744f6499f0f9b2dbf76696f2ae7ad8af9b23dde66d6af86c9dfb36986"

failures=0

# Diretório-base temporário único da suíte: cada caso usa um subdiretório dele, e nada é
# escrito dentro do repositório.
TEST_TMP="$(mktemp -d)"
trap 'rm -rf "$TEST_TMP"' EXIT

# shellcheck source=SCRIPTDIR/../lib/tests/assert.sh
source "$SCRIPT_DIR/../lib/tests/assert.sh"

BASH_BIN="$(command -v bash)"

# code_lines <file>: imprime as linhas de <file> que não são comentário de linha inteira.
code_lines() {
  grep -vE '^[[:space:]]*#' "$1" || true
}

# file_of <path>: o conteúdo de <path>, ou vazio se não existir.
file_of() {
  cat "$1" 2> /dev/null || true
}

# is_true <comando...>: imprime true se o comando sai com 0, senão false.
is_true() {
  if "$@"; then echo true; else echo false; fi
}

# A versão do cargo-deny fixada na lista (a fonte única; nenhuma suíte a repete).
DENY_VERSION="$(awk '$1 == "cargo-deny" { print $2; exit }' "$DEV_DEPS_TXT" 2> /dev/null || true)"

DENY_MISSING_MSG='Erro: o cargo-deny não foi encontrado no PATH. A checagem das licenças das dependências do nick (nick/deny.toml) precisa dele: rode "make dev-deps" na raiz do repositório e rode de novo.'

echo "== arquivos de licença =="
assert_exists "$ROOT_DIR/LICENSE" "o LICENSE existe na raiz"
assert_eq "$GPL3_SHA256" "$(sha256sum "$ROOT_DIR/LICENSE" 2> /dev/null | awk '{ print $1 }')" "o LICENSE é o texto integral da GPL-3.0, sem alterações (sha256sum do gpl-3.0.txt da FSF)"
package_license="$(awk '/^\[/ { section = $0; next } section == "[package]" && /^license[[:space:]]*=/' "$CRATE_DIR/Cargo.toml")"
assert_eq 'license = "GPL-3.0-only"' "$package_license" "o [package] do nick/Cargo.toml tem license = \"GPL-3.0-only\""
readme_license="$(awk '/^## / { inside = ($0 == "## Licença") } inside' "$ROOT_DIR/README.md")"
assert_eq "true" "$(is_true grep -qx '## Licença' "$ROOT_DIR/README.md")" "o README.md tem a seção ## Licença"
assert_contains "$readme_license" "GPL-3.0-only" "a seção ## Licença do README.md cita a GPL-3.0-only"
assert_contains "$readme_license" "Copyright (C) 2026 Mozart Pinho" "a seção ## Licença do README.md tem o aviso de copyright"
assert_contains "$readme_license" "LICENSE" "a seção ## Licença do README.md remete ao LICENSE"
install_text="$(file_of "$ROOT_DIR/INSTALL.md")"
assert_contains "$install_text" "cargo-deny" "o INSTALL.md cita o cargo-deny"
assert_contains "$install_text" "make dev-deps" "o INSTALL.md manda rodar o make dev-deps"
readme_tests="$(awk '/^## / { inside = ($0 == "## Testes") } inside' "$ROOT_DIR/README.md")"
assert_contains "$readme_tests" "cargo-deny" "a seção ## Testes do README.md diz que o make test exige o cargo-deny"
assert_eq "true" "$([ -n "$DENY_VERSION" ] && echo true || echo false)" "install/dev_deps.txt fixa a versão do cargo-deny (obtido: '$DENY_VERSION')"

echo
echo "== Parte A: a suíte com ferramentas falsas =="

# PATH mínimo, sem cargo e sem cargo-deny (os reais podem estar em ~/.cargo/bin ou em
# /usr/bin): só o que a suíte usa antes de chamar o cargo. O controle positivo prova que esse
# PATH, com os dois falsos, basta.
MIN_BIN="$TEST_TMP/min_bin"
mkdir -p "$MIN_BIN"
for tool in bash dirname awk; do
  ln -s "$(command -v "$tool")" "$MIN_BIN/$tool"
done

# O cargo falso: grava "<argv>|<cwd físico>" em FAKE_CARGO_LOG e, quando o subcomando (1º
# argumento) é o de FAKE_CARGO_FAIL, imprime uma saída de erro falsa e sai com 3.
FAKE_BIN="$TEST_TMP/fake_bin"
mkdir -p "$FAKE_BIN"
cat > "$FAKE_BIN/cargo" <<'FAKE'
#!/usr/bin/env bash
printf '%s|%s\n' "$*" "$(pwd -P)" >> "$FAKE_CARGO_LOG"
if [ -n "${FAKE_CARGO_FAIL:-}" ] && [ "$1" = "$FAKE_CARGO_FAIL" ]; then
  echo "saída falsa do cargo-deny: evil_dep GPL-2.0-only rejected" >&2
  exit 3
fi
exit 0
FAKE
chmod +x "$FAKE_BIN/cargo"
# O cargo-deny falso: só existe no PATH e responde ao --version.
cat > "$FAKE_BIN/cargo-deny" <<'FAKE'
#!/usr/bin/env bash
if [ "${1:-}" = "--version" ]; then
  echo "cargo-deny $FAKE_DENY_VERSION"
  exit 0
fi
exit 0
FAKE
chmod +x "$FAKE_BIN/cargo-deny"
MIN_WITH_CARGO_BIN="$TEST_TMP/min_with_cargo_bin"
cp -a "$MIN_BIN" "$MIN_WITH_CARGO_BIN"
ln -s "$FAKE_BIN/cargo" "$MIN_WITH_CARGO_BIN/cargo"
MIN_WITH_BOTH_BIN="$TEST_TMP/min_with_both_bin"
cp -a "$MIN_WITH_CARGO_BIN" "$MIN_WITH_BOTH_BIN"
ln -s "$FAKE_BIN/cargo-deny" "$MIN_WITH_BOTH_BIN/cargo-deny"

# run_suite_at <suite> <case_dir> [VAR=valor...]: roda <suite> com o cwd em <case_dir>/cwd
# (fora do crate, de propósito), o log do cargo falso em <case_dir>/cargo.log, os dois falsos
# no PATH, o cargo-deny falso na versão fixada e sem FAKE_CARGO_FAIL do ambiente. Os
# [VAR=valor] vêm por último, então vencem (ex: o PATH). Grava rc, out e err em <case_dir>.
run_suite_at() {
  local suite="$1" case_dir="$2" rc=0
  shift 2
  mkdir -p "$case_dir/cwd"
  (cd "$case_dir/cwd" && timeout 10 env -u FAKE_CARGO_FAIL FAKE_CARGO_LOG="$case_dir/cargo.log" \
    PATH="$MIN_WITH_BOTH_BIN" FAKE_DENY_VERSION="$DENY_VERSION" "$@" "$BASH_BIN" \
    "$suite" < /dev/null > "$case_dir/out" 2> "$case_dir/err") || rc=$?
  echo "$rc" > "$case_dir/rc"
}

# run_suite <case_dir> [VAR=valor...]: run_suite_at com a suíte real (nick/tests/test_licenses.sh).
run_suite() {
  run_suite_at "$LICENSES_SUITE" "$@"
}

# suite_in_tree <case_dir> [<conteúdo da lista>]: copia a suíte para uma árvore de mentira em
# <case_dir>/tree (tree/nick/tests/ e tree/install/), com tree/install/dev_deps.txt contendo
# <conteúdo da lista>, ou sem a lista quando ele é omitido. A suíte acha a lista a partir do
# crate (../install/), então a cópia lê a lista da árvore, e não a real. Imprime o caminho da
# cópia da suíte.
suite_in_tree() {
  local case_dir="$1"
  mkdir -p "$case_dir/tree/nick/tests" "$case_dir/tree/install"
  cp "$LICENSES_SUITE" "$case_dir/tree/nick/tests/test_licenses.sh"
  if [ "$#" -ge 2 ]; then
    printf '%s' "$2" > "$case_dir/tree/install/dev_deps.txt"
  fi
  echo "$case_dir/tree/nick/tests/test_licenses.sh"
}

crate_physical="$(cd "$CRATE_DIR" && pwd -P)"

echo "-- sem cargo no PATH --"
case_dir="$TEST_TMP/no_cargo"
run_suite "$case_dir" PATH="$MIN_BIN"
assert_eq "1" "$(file_of "$case_dir/rc")" "sem cargo no PATH: a suíte sai com 1"
assert_eq "Erro: o cargo não foi encontrado no PATH. A suíte Rust do nick (nick/) precisa dele: instale o Rust (rustup) e rode de novo." "$(file_of "$case_dir/err")" "sem cargo: a mesma mensagem do nick/tests/test_cargo.sh no stderr"
assert_eq "" "$(file_of "$case_dir/out")" "sem cargo: nada no stdout"

echo "-- sem cargo-deny no PATH --"
case_dir="$TEST_TMP/no_deny"
run_suite "$case_dir" PATH="$MIN_WITH_CARGO_BIN"
assert_eq "1" "$(file_of "$case_dir/rc")" "sem cargo-deny no PATH: a suíte sai com 1 (não pula a checagem)"
assert_eq "$DENY_MISSING_MSG" "$(file_of "$case_dir/err")" "sem cargo-deny: a mensagem exata no stderr, com o make dev-deps"
assert_eq "" "$(file_of "$case_dir/out")" "sem cargo-deny: nada no stdout"
assert_eq "" "$(file_of "$case_dir/cargo.log")" "sem cargo-deny: o cargo falso não foi chamado"

echo "-- cargo-deny em outra versão --"
case_dir="$TEST_TMP/other_version"
run_suite "$case_dir" FAKE_DENY_VERSION="0.0.1"
assert_eq "1" "$(file_of "$case_dir/rc")" "cargo-deny em outra versão: a suíte sai com 1"
assert_eq "Erro: o cargo-deny instalado é o 0.0.1, e o projeto fixa o $DENY_VERSION (install/dev_deps.txt): rode \"make dev-deps\" na raiz do repositório e rode de novo." "$(file_of "$case_dir/err")" "outra versão: a mensagem exata no stderr, com as duas versões"
assert_eq "" "$(file_of "$case_dir/out")" "outra versão: nada no stdout"
assert_eq "" "$(file_of "$case_dir/cargo.log")" "outra versão: o cargo falso não foi chamado"

echo "-- a lista (install/dev_deps.txt) ausente ou sem o cargo-deny --"
LIST_MSG='Erro: o install/dev_deps.txt não existe ou não fixa a versão do cargo-deny (uma linha "cargo-deny <versão>"): confira a lista na raiz do repositório e rode de novo.'
case_dir="$TEST_TMP/tree_control"
run_suite_at "$(suite_in_tree "$case_dir" "cargo-deny $DENY_VERSION
")" "$case_dir"
assert_eq "0" "$(file_of "$case_dir/rc")" "controle positivo: a cópia da suíte numa árvore de mentira, com a lista fixando a versão, sai com 0"
case_dir="$TEST_TMP/tree_no_list"
run_suite_at "$(suite_in_tree "$case_dir")" "$case_dir"
assert_eq "1" "$(file_of "$case_dir/rc")" "sem a lista: a suíte sai com 1"
assert_eq "$LIST_MSG" "$(file_of "$case_dir/err")" "sem a lista: a mensagem exata no stderr (não o erro cru do awk)"
assert_eq "" "$(file_of "$case_dir/out")" "sem a lista: nada no stdout"
assert_eq "" "$(file_of "$case_dir/cargo.log")" "sem a lista: o cargo falso não foi chamado"
case_dir="$TEST_TMP/tree_no_deny"
run_suite_at "$(suite_in_tree "$case_dir" "# só outra ferramenta
other-tool 1.0.0
")" "$case_dir"
assert_eq "1" "$(file_of "$case_dir/rc")" "lista sem o cargo-deny: a suíte sai com 1"
assert_eq "$LIST_MSG" "$(file_of "$case_dir/err")" "lista sem o cargo-deny: a mensagem exata no stderr"
assert_eq "" "$(file_of "$case_dir/cargo.log")" "lista sem o cargo-deny: o cargo falso não foi chamado"
case_dir="$TEST_TMP/tree_duplicate"
run_suite_at "$(suite_in_tree "$case_dir" "cargo-deny $DENY_VERSION
cargo-deny 0.0.1
")" "$case_dir"
assert_eq "0" "$(file_of "$case_dir/rc")" "cargo-deny repetido na lista: vale a 1ª linha (a suíte nunca lê duas versões)"

echo "-- a chamada do cargo-deny, com o cwd no crate --"
case_dir="$TEST_TMP/calls"
run_suite "$case_dir"
assert_eq "0" "$(file_of "$case_dir/rc")" "controle positivo: o mesmo PATH mínimo com os dois falsos, na versão fixada: a suíte sai com 0"
assert_eq "deny --locked check licenses|$crate_physical" "$(file_of "$case_dir/cargo.log")" "cargo deny --locked check licenses, no crate nick/ (de outro cwd)"

echo "-- o cargo-deny falhando faz a suíte falhar --"
case_dir="$TEST_TMP/deny_fails"
run_suite "$case_dir" FAKE_CARGO_FAIL="deny"
assert_eq "true" "$([ "$(file_of "$case_dir/rc")" != "0" ] && echo true || echo false)" "cargo deny falhando: a suíte sai com código ≠ 0 (obtido: $(file_of "$case_dir/rc"))"
assert_contains "$(file_of "$case_dir/err")" "saída falsa do cargo-deny: evil_dep GPL-2.0-only rejected" "cargo deny falhando: a saída dele (pacote e licença) não é engolida"
assert_eq "Erro: alguma dependência do nick tem licença fora da lista aceita (nick/deny.toml). O pacote e a licença estão na saída do cargo-deny acima." "$(tail -n 1 "$case_dir/err" 2> /dev/null || true)" "cargo deny falhando: a última linha do stderr explica em PT-BR"

echo
echo "== Parte B: a lista (nick/deny.toml) com o cargo-deny real =="

# make_crate <case_dir> <dep> [<licença>]: monta em <case_dir> um crate raiz (root/, licença
# GPL-3.0-only, com uma cópia do nick/deny.toml) que depende por caminho de <dep> (dep/), com
# license = "<licença>" ou sem o campo. Gera o Cargo.lock offline e roda o
# cargo deny --locked check licenses real em root/. Grava lock_rc, rc e out (stdout e stderr
# juntos) em <case_dir>.
make_crate() {
  local case_dir="$1" dep="$2" license="${3:-}" rc=0 lock_rc=0
  mkdir -p "$case_dir/root/src" "$case_dir/dep/src"
  printf '[package]\nname = "root_crate"\nversion = "0.1.0"\nedition = "2021"\nlicense = "GPL-3.0-only"\n\n[dependencies]\n%s = { path = "../dep" }\n' "$dep" > "$case_dir/root/Cargo.toml"
  echo 'fn main() {}' > "$case_dir/root/src/main.rs"
  printf '[package]\nname = "%s"\nversion = "0.1.0"\nedition = "2021"\n' "$dep" > "$case_dir/dep/Cargo.toml"
  if [ -n "$license" ]; then
    printf 'license = "%s"\n' "$license" >> "$case_dir/dep/Cargo.toml"
  fi
  : > "$case_dir/dep/src/lib.rs"
  cp "$DENY_TOML" "$case_dir/root/deny.toml" 2> /dev/null || true
  (cd "$case_dir/root" && CARGO_NET_OFFLINE=true timeout 60 cargo generate-lockfile \
    > "$case_dir/lock_out" 2>&1) || lock_rc=$?
  echo "$lock_rc" > "$case_dir/lock_rc"
  (cd "$case_dir/root" && CARGO_NET_OFFLINE=true CARGO_TERM_COLOR=never timeout 60 \
    cargo deny --locked check licenses < /dev/null > "$case_dir/out" 2>&1) || rc=$?
  echo "$rc" > "$case_dir/rc"
}

real_deny_version="$(cargo-deny --version 2> /dev/null || true)"
if ! command -v cargo > /dev/null 2>&1 || ! command -v cargo-deny > /dev/null 2>&1; then
  echo "  FAIL: a Parte B precisa do cargo e do cargo-deny no PATH: rode \"make dev-deps\" na raiz do repositório e rode de novo."
  failures=$((failures + 1))
elif [ "$real_deny_version" != "cargo-deny $DENY_VERSION" ]; then
  echo "  FAIL: a Parte B precisa do cargo-deny $DENY_VERSION (install/dev_deps.txt), e o instalado é '$real_deny_version': rode \"make dev-deps\" na raiz do repositório e rode de novo."
  failures=$((failures + 1))
else
  assert_exists "$DENY_TOML" "a lista aceita fica em nick/deny.toml"

  case_dir="$TEST_TMP/b_rejected"
  make_crate "$case_dir" evil_dep "GPL-2.0-only"
  assert_eq "0" "$(file_of "$case_dir/lock_rc")" "recusada: o crate de mentira monta (Cargo.lock offline)"
  assert_eq "true" "$([ "$(file_of "$case_dir/rc")" != "0" ] && echo true || echo false)" "recusada: uma dependência GPL-2.0-only faz a checagem falhar (obtido: $(file_of "$case_dir/rc"))"
  assert_contains "$(file_of "$case_dir/out")" "evil_dep" "recusada: a saída cita o pacote"
  assert_contains "$(file_of "$case_dir/out")" "GPL-2.0-only" "recusada: a saída cita a licença"

  case_dir="$TEST_TMP/b_unlicensed"
  make_crate "$case_dir" bare_dep
  assert_eq "0" "$(file_of "$case_dir/lock_rc")" "sem licença: o crate de mentira monta (Cargo.lock offline)"
  assert_eq "true" "$([ "$(file_of "$case_dir/rc")" != "0" ] && echo true || echo false)" "sem licença: uma dependência sem license faz a checagem falhar (obtido: $(file_of "$case_dir/rc"))"
  assert_contains "$(file_of "$case_dir/out")" "bare_dep" "sem licença: a saída cita o pacote"

  # Controle positivo: a mesma montagem, com uma licença aceita, passa. Prova que as recusas
  # acima são pela licença, e não por erro de montagem do crate.
  case_dir="$TEST_TMP/b_accepted"
  make_crate "$case_dir" evil_dep "MIT"
  assert_eq "0" "$(file_of "$case_dir/rc")" "controle positivo: a mesma dependência com MIT passa$([ "$(file_of "$case_dir/rc")" = "0" ] || echo " — $(file_of "$case_dir/out")")"

  # As expressões que as dependências de hoje exigem (protegem a lista contra um corte que
  # quebraria o make test real).
  expression_index=0
  for expression in "Zlib" "WTFPL" "Apache-2.0 WITH LLVM-exception" \
    "(MIT OR Apache-2.0) AND Unicode-3.0" "(MIT OR Apache-2.0) AND Unicode-DFS-2016"; do
    expression_index=$((expression_index + 1))
    case_dir="$TEST_TMP/b_expression_$expression_index"
    make_crate "$case_dir" some_dep "$expression"
    assert_eq "0" "$(file_of "$case_dir/rc")" "aceita: $expression$([ "$(file_of "$case_dir/rc")" = "0" ] || echo " — $(file_of "$case_dir/out")")"
  done
fi

echo
echo "== estrutural =="
assert_exists "$LICENSES_SUITE" "a suíte fica em nick/tests/test_licenses.sh (test_*.sh direto num tests/: o tests/run_all.sh a acha sozinho)"
assert_eq "#!/usr/bin/env bash" "$(head -n 1 "$LICENSES_SUITE" 2> /dev/null || true)" "nick/tests/test_licenses.sh começa com o shebang #!/usr/bin/env bash"
assert_eq "set -euo pipefail" "$(code_lines "$LICENSES_SUITE" 2> /dev/null | grep -m 1 -v '^$' || true)" "a 1ª linha de código de nick/tests/test_licenses.sh é set -euo pipefail"
assert_eq "" "$(code_lines "$LICENSES_SUITE" 2> /dev/null | grep -n '\[\[' || true)" "nick/tests/test_licenses.sh usa [ ], não [[ ]]"
assert_eq "true" "$([ -x "$LICENSES_SUITE" ] && [ -x "$SCRIPT_DIR/test_licenses_suite.sh" ] && echo true || echo false)" "as duas suítes têm bit de execução"
if [ -n "$DENY_VERSION" ]; then
  assert_eq "" "$(grep -lF "$DENY_VERSION" "$LICENSES_SUITE" "$SCRIPT_DIR/test_licenses_suite.sh" 2> /dev/null || true)" "a versão fixada do cargo-deny só aparece na lista (fonte única), não nas suítes"
fi

echo
echo "== shellcheck -x nas duas suítes =="
if command -v shellcheck > /dev/null 2>&1; then
  for checked in "$LICENSES_SUITE" "$SCRIPT_DIR/test_licenses_suite.sh"; do
    sc_rc=0
    sc_out="$(shellcheck -x "$checked" 2>&1)" || sc_rc=$?
    assert_eq "0" "$sc_rc" "shellcheck -x limpo: ${checked#"$ROOT_DIR"/}${sc_out:+ — $sc_out}"
  done
else
  echo "  PULADO: shellcheck não instalado"
fi

echo
if [ "$failures" -gt 0 ]; then
  echo "$failures teste(s) falharam."
  exit 1
fi
echo "Todos os testes passaram."

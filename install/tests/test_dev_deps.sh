#!/usr/bin/env bash
#
# test_dev_deps: testes em bash puro (sem framework) do install/dev_deps.sh, chamado pelo
# make dev-deps (NS-74), que instala as ferramentas de desenvolvimento de install/dev_deps.txt
# com cargo install --locked <crate>@<versão>. Nunca roda o cargo install real (gravaria no
# ~/.cargo/bin e baixaria da rede): cada caso põe num PATH mínimo um cargo falso, que grava o
# argv num log e falha quando pedido, e ferramentas falsas que respondem ao --version com a
# versão escolhida pelo caso. Os casos usam listas próprias no TEST_TMP (NICK_DEV_DEPS_FILE),
# menos um, que confere a lista real.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
DEV_DEPS_SH="$ROOT_DIR/install/dev_deps.sh"
DEV_DEPS_TXT="$ROOT_DIR/install/dev_deps.txt"
MAKEFILE="$ROOT_DIR/Makefile"

failures=0

# Diretório-base temporário único da suíte: cada caso usa um subdiretório dele.
TEST_TMP="$(mktemp -d)"
trap 'rm -rf "$TEST_TMP"' EXIT

# shellcheck source=SCRIPTDIR/../../lib/tests/assert.sh
source "$ROOT_DIR/lib/tests/assert.sh"

BASH_BIN="$(command -v bash)"

# file_of <path>: o conteúdo de <path>, ou vazio se não existir.
file_of() {
  cat "$1" 2> /dev/null || true
}

# code_lines <file>: as linhas de <file> que não são comentário de linha inteira.
code_lines() {
  grep -vE '^[[:space:]]*#' "$1" || true
}

# PATH mínimo, sem cargo e sem nenhuma ferramenta de desenvolvimento (o cargo real pode estar em
# ~/.cargo/bin ou em /usr/bin): só o que o dev_deps.sh usa. O controle positivo prova que esse
# PATH, com o cargo falso, basta.
MIN_BIN="$TEST_TMP/min_bin"
mkdir -p "$MIN_BIN"
for tool in bash dirname; do
  ln -s "$(command -v "$tool")" "$MIN_BIN/$tool"
done

# O cargo falso: grava o argv em FAKE_CARGO_LOG e sai com 3 quando o argv contém o texto de
# FAKE_CARGO_FAIL.
FAKE_CARGO="$TEST_TMP/fake-cargo"
cat > "$FAKE_CARGO" <<'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$*" >> "$FAKE_CARGO_LOG"
if [ -n "${FAKE_CARGO_FAIL:-}" ]; then
  case "$*" in
    *"$FAKE_CARGO_FAIL"*)
      echo "erro de instalação falso" >&2
      exit 3
      ;;
  esac
fi
exit 0
FAKE
chmod +x "$FAKE_CARGO"

# bin_dir <case_dir> [<nome>=<versão>...]: monta <case_dir>/bin com o PATH mínimo, o cargo
# falso e, para cada <nome>=<versão>, uma ferramenta falsa <nome> que responde ao --version
# com "<nome> <versão>". Imprime o caminho do diretório.
bin_dir() {
  local case_dir="$1" spec name version
  shift
  mkdir -p "$case_dir"
  cp -a "$MIN_BIN" "$case_dir/bin"
  ln -s "$FAKE_CARGO" "$case_dir/bin/cargo"
  for spec in "$@"; do
    name="${spec%%=*}"
    version="${spec#*=}"
    printf '#!/usr/bin/env bash\necho "%s %s"\n' "$name" "$version" > "$case_dir/bin/$name"
    chmod +x "$case_dir/bin/$name"
  done
  echo "$case_dir/bin"
}

# run_dev_deps <case_dir> [VAR=valor...]: roda o install/dev_deps.sh com o cwd em
# <case_dir>/cwd (fora do repositório, de propósito), o log do cargo falso em
# <case_dir>/cargo.log, o PATH de <case_dir>/bin e a lista <case_dir>/list. Os [VAR=valor]
# vêm por último, então vencem (ex: o PATH ou o NICK_DEV_DEPS_FILE). Grava rc, out e err em
# <case_dir>.
run_dev_deps() {
  local case_dir="$1" rc=0
  shift
  mkdir -p "$case_dir/cwd"
  (cd "$case_dir/cwd" && timeout 10 env -u FAKE_CARGO_FAIL -u NICK_DEV_DEPS_FILE \
    FAKE_CARGO_LOG="$case_dir/cargo.log" PATH="$case_dir/bin" \
    NICK_DEV_DEPS_FILE="$case_dir/list" "$@" "$BASH_BIN" "$DEV_DEPS_SH" < /dev/null \
    > "$case_dir/out" 2> "$case_dir/err") || rc=$?
  echo "$rc" > "$case_dir/rc"
}

echo "== ferramenta ausente: instala a versão fixada =="
case_dir="$TEST_TMP/absent"
bin_dir "$case_dir" > /dev/null
printf 'tool-a 1.2.3\n' > "$case_dir/list"
run_dev_deps "$case_dir"
assert_eq "0" "$(file_of "$case_dir/rc")" "ausente: sai com 0 (controle positivo do PATH mínimo com o cargo falso)"
assert_eq "install --locked tool-a@1.2.3" "$(file_of "$case_dir/cargo.log")" "ausente: chama cargo install --locked tool-a@1.2.3"

echo
echo "== mesma versão já instalada: não reinstala =="
case_dir="$TEST_TMP/same"
bin_dir "$case_dir" tool-a=1.2.3 > /dev/null
printf 'tool-a 1.2.3\n' > "$case_dir/list"
run_dev_deps "$case_dir"
assert_eq "0" "$(file_of "$case_dir/rc")" "mesma versão: sai com 0"
assert_not_exists "$case_dir/cargo.log" "mesma versão: o cargo não é chamado"
assert_contains "$(file_of "$case_dir/out")" "tool-a 1.2.3 já está instalado" "mesma versão: a saída diz que já está instalado"

echo
echo "== versão diferente instalada: instala a fixada =="
case_dir="$TEST_TMP/other"
bin_dir "$case_dir" tool-a=1.0.0 > /dev/null
printf 'tool-a 1.2.3\n' > "$case_dir/list"
run_dev_deps "$case_dir"
assert_eq "0" "$(file_of "$case_dir/rc")" "outra versão: sai com 0"
assert_eq "install --locked tool-a@1.2.3" "$(file_of "$case_dir/cargo.log")" "outra versão: chama cargo install --locked tool-a@1.2.3 (controle positivo do caso anterior)"

echo
echo "== uma falha não para as outras =="
case_dir="$TEST_TMP/fail_first"
bin_dir "$case_dir" > /dev/null
printf 'tool-a 1.2.3\ntool-b 4.5.6\n' > "$case_dir/list"
run_dev_deps "$case_dir" FAKE_CARGO_FAIL="tool-a@"
assert_eq "1" "$(file_of "$case_dir/rc")" "a 1ª falha: sai com 1"
assert_eq "install --locked tool-a@1.2.3
install --locked tool-b@4.5.6" "$(file_of "$case_dir/cargo.log")" "a 1ª falha: a 2ª também é tentada"
assert_contains "$(file_of "$case_dir/out")" "1 de 2 ferramentas falharam:
  - tool-a 1.2.3" "a 1ª falha: o resumo cita a 1ª"
assert_not_contains "$(file_of "$case_dir/out")" "  - tool-b" "a 1ª falha: o resumo não cita a 2ª, que passou"

echo
echo "== sem cargo no PATH =="
case_dir="$TEST_TMP/no_cargo"
bin_dir "$case_dir" > /dev/null
rm "$case_dir/bin/cargo"
printf 'tool-a 1.2.3\n' > "$case_dir/list"
run_dev_deps "$case_dir"
assert_eq "1" "$(file_of "$case_dir/rc")" "sem cargo: sai com 1"
assert_eq "Erro: o cargo não foi encontrado no PATH. O make dev-deps precisa dele para instalar as ferramentas de desenvolvimento do nick (install/dev_deps.txt): instale o Rust (rustup) e rode de novo." "$(file_of "$case_dir/err")" "sem cargo: a mensagem exata no stderr"
assert_eq "" "$(file_of "$case_dir/out")" "sem cargo: nada no stdout"

echo
echo "== lista ausente =="
case_dir="$TEST_TMP/no_list"
bin_dir "$case_dir" > /dev/null
run_dev_deps "$case_dir"
assert_eq "1" "$(file_of "$case_dir/rc")" "lista ausente: sai com 1"
assert_eq "Erro: a lista das ferramentas de desenvolvimento não foi encontrada: $case_dir/list." "$(file_of "$case_dir/err")" "lista ausente: a mensagem exata no stderr"
assert_not_exists "$case_dir/cargo.log" "lista ausente: o cargo não é chamado"

echo
echo "== linha malformada: recusa a lista antes de instalar qualquer coisa =="
case_dir="$TEST_TMP/malformed_one"
bin_dir "$case_dir" > /dev/null
printf 'tool-a 1.2.3\ntool-b\ntool-c 7.8.9\n' > "$case_dir/list"
run_dev_deps "$case_dir"
assert_eq "1" "$(file_of "$case_dir/rc")" "um campo só: sai com 1"
assert_eq "Erro: $case_dir/list, linha 2: esperado \"<crate> <versão>\", obtido \"tool-b\". Nada foi instalado." "$(file_of "$case_dir/err")" "um campo só: o erro cita o número da linha"
assert_not_exists "$case_dir/cargo.log" "um campo só: o cargo não é chamado nem para as linhas válidas"
case_dir="$TEST_TMP/malformed_three"
bin_dir "$case_dir" > /dev/null
printf '# cabeçalho\n\ntool-a 1.2.3 extra\ntool-b 4.5.6\n' > "$case_dir/list"
run_dev_deps "$case_dir"
assert_eq "1" "$(file_of "$case_dir/rc")" "três campos: sai com 1"
assert_eq "Erro: $case_dir/list, linha 3: esperado \"<crate> <versão>\", obtido \"tool-a 1.2.3 extra\". Nada foi instalado." "$(file_of "$case_dir/err")" "três campos: o erro cita o número da linha (contando comentário e linha vazia)"
assert_not_exists "$case_dir/cargo.log" "três campos: o cargo não é chamado nem para a linha válida"
case_dir="$TEST_TMP/duplicate"
bin_dir "$case_dir" > /dev/null
printf 'tool-a 1.2.3\n# comentário\ntool-a 1.2.4\ntool-b 4.5.6\n' > "$case_dir/list"
run_dev_deps "$case_dir"
assert_eq "1" "$(file_of "$case_dir/rc")" "crate repetido: sai com 1"
assert_eq "Erro: $case_dir/list, linha 3: o crate \"tool-a\" já aparece na linha 1. Nada foi instalado." "$(file_of "$case_dir/err")" "crate repetido: o erro cita as duas linhas"
assert_not_exists "$case_dir/cargo.log" "crate repetido: o cargo não é chamado nem para as linhas válidas"

echo
echo "== linhas vazias e comentários são ignorados =="
case_dir="$TEST_TMP/comments"
bin_dir "$case_dir" > /dev/null
printf '# comentário\n\n   \n  # comentário recuado\ntool-a 1.2.3\n' > "$case_dir/list"
run_dev_deps "$case_dir"
assert_eq "0" "$(file_of "$case_dir/rc")" "comentários: sai com 0"
assert_eq "install --locked tool-a@1.2.3" "$(file_of "$case_dir/cargo.log")" "comentários: só a linha da ferramenta vira cargo install"

echo
echo "== a lista real (install/dev_deps.txt) =="
deny_version="$(awk '$1 == "cargo-deny" { print $2; exit }' "$DEV_DEPS_TXT" 2> /dev/null || true)"
assert_eq "true" "$([ -n "$deny_version" ] && echo true || echo false)" "a lista real fixa uma versão do cargo-deny (obtido: '$deny_version')"
case_dir="$TEST_TMP/real_list"
bin_dir "$case_dir" "cargo-deny=$deny_version" > /dev/null
run_dev_deps "$case_dir" NICK_DEV_DEPS_FILE=
assert_eq "0" "$(file_of "$case_dir/rc")" "a lista real é válida (com NICK_DEV_DEPS_FILE vazio, o padrão é install/dev_deps.txt)"
assert_not_exists "$case_dir/cargo.log" "a lista real, com o cargo-deny já na versão fixada: nada é instalado"
assert_contains "$(file_of "$case_dir/out")" "cargo-deny $deny_version já está instalado" "a lista real tem o cargo-deny"

echo
echo "== Makefile: dev-deps chama o script =="
make_n() {
  (cd "$ROOT_DIR" && env -u MAKEFLAGS -u MFLAGS -u MAKELEVEL make -n "$@" 2>&1) || true
}
assert_eq "bash install/dev_deps.sh" "$(make_n dev-deps)" "make -n dev-deps"
assert_eq "bash tests/run_all.sh" "$(make_n)" "make sem alvo continua rodando só o test"
makefile_text="$(file_of "$MAKEFILE")"
assert_eq "true" "$(grep -qx '\.PHONY: dev-deps' <<< "$makefile_text" && echo true || echo false)" "o Makefile declara .PHONY: dev-deps"

echo
echo "== estrutural: o dev_deps.sh e esta suíte =="
assert_eq "#!/usr/bin/env bash" "$(head -n 1 "$DEV_DEPS_SH" 2> /dev/null || true)" "dev_deps.sh começa com o shebang"
assert_eq "set -euo pipefail" "$(code_lines "$DEV_DEPS_SH" | grep -v '^$' | sed -n 1p)" "a 1ª linha de código do dev_deps.sh é set -euo pipefail"
assert_eq "" "$(code_lines "$DEV_DEPS_SH" | grep -n '\[\[' || true)" "dev_deps.sh usa [ ], não [[ ]]"
assert_eq "" "$(code_lines "$DEV_DEPS_SH" | grep -w sudo || true)" "dev_deps.sh não tem sudo no código"
assert_eq "true" "$([ -x "$DEV_DEPS_SH" ] && [ -x "${BASH_SOURCE[0]}" ] && echo true || echo false)" "dev_deps.sh e a suíte têm bit de execução"
if [ -n "$deny_version" ]; then
  assert_eq "" "$(grep -lF "$deny_version" "$DEV_DEPS_SH" "${BASH_SOURCE[0]}" || true)" "a versão fixada do cargo-deny só aparece na lista (fonte única), não no script nem na suíte"
fi

echo
echo "== shellcheck -x no dev_deps.sh e nesta suíte =="
if command -v shellcheck > /dev/null 2>&1; then
  for checked in "$DEV_DEPS_SH" "${BASH_SOURCE[0]}"; do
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

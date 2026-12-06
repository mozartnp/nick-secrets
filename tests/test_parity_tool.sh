#!/usr/bin/env bash
#
# test_parity_tool: testes em bash puro (sem framework) da ferramenta de paridade
# (tests/parity/parity.sh, NS-77), a biblioteca que roda a versão em bash e a versão em Rust de
# uma peça do nick no mesmo caso e compara stdout, stderr e código de saída byte a byte. É a
# suíte-guarda da ferramenta: cada diferença que ela precisa pegar tem um controle negativo
# (stdout, stderr, código, um \r no fim, um byte NUL, um tempo esgotado), e dois comandos
# idênticos têm o controle positivo. Sem isso, uma ferramenta quebrada "aprovaria" tudo. Também
# guarda o tests/nick_bin.sh, o helper que compila o nick para as suítes em bash. Cada caso
# roda num bash -c separado, que dá source na ferramenta; nada é escrito no repositório. Achada
# pelo tests/run_all.sh (make test) sozinha.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
PARITY_SH="$SCRIPT_DIR/parity/parity.sh"
NICK_BIN_SH="$SCRIPT_DIR/nick_bin.sh"

failures=0

# Diretório-base temporário único da suíte: cada caso usa um subdiretório dele, e nada é
# escrito dentro do repositório.
TEST_TMP="$(mktemp -d)"
trap 'rm -rf "$TEST_TMP"' EXIT

# shellcheck source=SCRIPTDIR/../lib/tests/assert.sh
source "$ROOT_DIR/lib/tests/assert.sh"

# code_lines <file>: imprime as linhas de <file> que não são comentário de linha inteira.
code_lines() {
  grep -vE '^[[:space:]]*#' "$1" || true
}

# file_of <path>: o conteúdo de <path>, ou vazio se não existir.
file_of() {
  cat "$1" 2> /dev/null || true
}

# run_case <case_dir> <commands>: num bash separado, com set -euo pipefail, dá source na
# ferramenta, chama parity_init <case_dir>/work, roda <commands> com o cwd na raiz do repositório
# e grava a saída em <case_dir>/out (stdout e stderr juntos) e o código em <case_dir>/rc. O
# diretório do caso de paridade é <case_dir>/dir.
run_case() {
  local case_dir="$1" rc=0
  mkdir -p "$case_dir/dir"
  (cd "$ROOT_DIR" && timeout 30 bash -c "set -euo pipefail; source '$PARITY_SH'; parity_init '$case_dir/work'; $2" \
    < /dev/null > "$case_dir/out" 2>&1) || rc=$?
  echo "$rc" > "$case_dir/rc"
}

# counters <case_dir>: os três contadores (casos, iguais, diferentes) que o caso gravou em
# <case_dir>/counters.
counters() {
  file_of "$1/counters"
}

# The command that prints the three counters into $1/counters, after the cases.
counters_cmd() {
  printf '%s' "printf '%s %s %s' \"\$PARITY_CASES\" \"\$PARITY_EQUAL\" \"\$PARITY_DIFFERENT\" > '$1/counters'"
}

echo "== estrutura: biblioteca carregada com source, fora do padrão de suíte =="
assert_eq "# shellcheck shell=bash" "$(head -n1 "$PARITY_SH" 2> /dev/null || true)" "a 1ª linha é a diretiva '# shellcheck shell=bash' (sem shebang)"
assert_eq "sem bit de execução" "$([ -e "$PARITY_SH" ] && [ ! -x "$PARITY_SH" ] && echo 'sem bit de execução' || echo 'executável ou inexistente')" "tests/parity/parity.sh existe e não tem bit de execução"
parity_code="$(code_lines "$PARITY_SH" 2> /dev/null || true)"
assert_eq "" "$(grep -nE '(^|[;&|[:space:]])set[[:space:]]+[-+]' <<< "$parity_code" || true)" "nenhum set -e/set -o (nem outro set) fora de comentário"
assert_eq "" "$(grep -nwE 'exit|source|eval' <<< "$parity_code" || true)" "nenhum exit, source ou eval fora de comentário"
assert_eq "" "$(find "$SCRIPT_DIR/parity" -name 'test_*' 2> /dev/null || true)" "nenhum arquivo test_* em tests/parity/ (a ferramenta não é suíte)"
load_dir="$TEST_TMP/load"
mkdir -p "$load_dir"
timeout 5 bash --norc --noprofile -c "source '$PARITY_SH' > '$load_dir/out' 2>&1; declare -F | sed 's/^declare -f //' | LC_ALL=C sort > '$load_dir/funcs'" < /dev/null || true
assert_eq "" "$(file_of "$load_dir/out")" "source tests/parity/parity.sh não imprime nada"
assert_eq "" "$(grep -v '^parity_' "$load_dir/funcs" 2> /dev/null || true)" "toda função da ferramenta começa com parity_"
for parity_fn in parity_init parity_case parity_report; do
  assert_contains "$(file_of "$load_dir/funcs")" "$parity_fn" "a ferramenta define $parity_fn"
done

echo
echo "== controle positivo: dois comandos idênticos passam =="
same_dir="$TEST_TMP/same"
same_cmd="printf 'saída\n'; printf 'erro\n' >&2; exit 3"
run_case "$same_dir" "parity_case iguais '$same_dir/dir' \"$same_cmd\" \"$same_cmd\" && echo RETORNO=0 || echo RETORNO=\$?; $(counters_cmd "$same_dir")"
assert_contains "$(file_of "$same_dir/out")" "  OK: iguais" "comandos idênticos: imprime '  OK: <nome>'"
assert_not_contains "$(file_of "$same_dir/out")" "DIFERENÇA" "comandos idênticos: nenhuma diferença"
assert_contains "$(file_of "$same_dir/out")" "RETORNO=0" "comandos idênticos: parity_case retorna 0"
assert_eq "1 1 0" "$(counters "$same_dir")" "comandos idênticos: 1 caso, 1 igual, 0 diferente"
assert_eq "0" "$(file_of "$same_dir/rc")" "comandos idênticos: o chamador segue (código 0)"

echo
echo "== controles negativos: cada diferença é pega, com o lado que diferiu =="
# neg_case <nome> <esperado no rótulo> <cmd_bash> <cmd_rust>
neg_case() {
  local name="$1" label="$2" neg_dir="$TEST_TMP/neg_$1"
  run_case "$neg_dir" "parity_case $name '$neg_dir/dir' $(printf '%q' "$3") $(printf '%q' "$4") && echo RETORNO=0 || echo RETORNO=\$?; $(counters_cmd "$neg_dir")"
  assert_contains "$(file_of "$neg_dir/out")" "  DIFERENÇA: $name ($label)" "$name: imprime '  DIFERENÇA: $name ($label)'"
  assert_not_contains "$(file_of "$neg_dir/out")" "  OK: $name" "$name: não imprime OK"
  assert_contains "$(file_of "$neg_dir/out")" "RETORNO=1" "$name: parity_case retorna 1"
  assert_eq "1 0 1" "$(counters "$neg_dir")" "$name: 1 caso, 0 igual, 1 diferente"
}
neg_case so_stdout "stdout" "printf 'a\n'" "printf 'b\n'"
neg_case so_stderr "stderr" "printf 'a\n' >&2" "printf 'b\n' >&2"
neg_case so_codigo "código" "exit 1" "exit 2"
neg_case cr_no_fim "stdout" "printf 'a\n'" "printf 'a\r\n'"
neg_case byte_nul "stderr" "printf 'a\n' >&2" "printf 'a\0\n' >&2"
neg_case nl_no_fim "stdout" "printf 'a'" "printf 'a\n'"
neg_case tudo "stdout, stderr, código" "printf a; printf b >&2; exit 1" "printf c; printf d >&2; exit 2"

# Os dois lados aparecem em forma visível: o \r e o NUL não somem no terminal.
assert_contains "$(file_of "$TEST_TMP/neg_cr_no_fim/out")" "a^M\$" "\\r no fim: os dois lados aparecem com cat -A (o \\r vira ^M)"
assert_contains "$(file_of "$TEST_TMP/neg_byte_nul/out")" "a^@\$" "byte NUL: os dois lados aparecem com cat -A (o NUL vira ^@)"
assert_contains "$(file_of "$TEST_TMP/neg_so_codigo/out")" "bash: 1" "código diferente: mostra o código do lado bash"
assert_contains "$(file_of "$TEST_TMP/neg_so_codigo/out")" "rust: 2" "código diferente: mostra o código do lado Rust"

echo
echo "== tempo esgotado: um lado que trava é diferença, mesmo que os dois travem =="
slow_dir="$TEST_TMP/slow"
run_case "$slow_dir" "PARITY_TIMEOUT=1; parity_case lento '$slow_dir/dir' 'sleep 20' 'sleep 20' || true; $(counters_cmd "$slow_dir")"
assert_contains "$(file_of "$slow_dir/out")" "  DIFERENÇA: lento (tempo esgotado)" "os dois lados travados: DIFERENÇA (tempo esgotado), não OK"
assert_eq "1 0 1" "$(counters "$slow_dir")" "os dois lados travados: conta como diferente"

echo
echo "== ambiente limpo: só PATH, HOME e LC_ALL do caso, cwd no caso e stdin em /dev/null =="
env_dir="$TEST_TMP/env"
mkdir -p "$env_dir/dir/sub"
# O mesmo comando dos dois lados, gravando o que ele vê num arquivo do lado. Aspas simples
# intencionais: o $HOME, o $PWD e o $1 são do comando do caso, não daqui.
# shellcheck disable=SC2016
env_probe='{ env | LC_ALL=C sort | grep -v "^_=" | grep -v "^SHLVL=" | grep -v "^PWD=" | grep -v "^OLDPWD="; printf "cwd=%s\n" "$PWD"; printf "stdin=%s\n" "$(cat)"; } > "$HOME/../seen_$1"'
run_case "$env_dir" "export STACK_DESCRIPTION=herdada JAIL_ENABLED=true; PARITY_LC_ALL=pt_BR.UTF-8; parity_case ambiente '$env_dir/dir/sub' $(printf '%q' "set -- bash; $env_probe") $(printf '%q' "set -- rust; $env_probe")"
env_seen_bash="$(find "$env_dir/work" -name seen_bash -exec cat {} \; 2> /dev/null || true)"
env_seen_rust="$(find "$env_dir/work" -name seen_rust -exec cat {} \; 2> /dev/null || true)"
assert_contains "$(file_of "$env_dir/out")" "  OK: ambiente" "o mesmo comando dos dois lados: OK"
assert_not_contains "$env_seen_bash" "STACK_DESCRIPTION" "uma variável herdada com nome de chave (STACK_DESCRIPTION) não chega ao comando"
assert_not_contains "$env_seen_bash" "JAIL_ENABLED" "JAIL_ENABLED herdada não chega ao comando"
assert_contains "$env_seen_bash" "LC_ALL=pt_BR.UTF-8" "LC_ALL é o do caso (PARITY_LC_ALL)"
assert_eq "HOME LC_ALL PATH" "$(grep -oE '^[A-Z_]+=' <<< "$env_seen_bash" | tr -d '=' | paste -sd ' ' -)" "o ambiente tem só HOME, LC_ALL e PATH (fora as que o bash cria: PWD, OLDPWD, SHLVL, _)"
assert_contains "$env_seen_bash" "cwd=$env_dir/dir/sub" "o cwd é o diretório do caso"
assert_contains "$env_seen_bash" "stdin=" "stdin lido"
assert_eq "" "$(grep '^stdin=.' <<< "$env_seen_bash" || true)" "stdin em /dev/null: nada a ler"
assert_eq "$(grep '^HOME=' <<< "$env_seen_bash")" "$(grep '^HOME=' <<< "$env_seen_rust")" "os dois lados têm o mesmo HOME (o do caso)"
assert_not_contains "$env_seen_bash" "HOME=$HOME"$'\n' "o HOME não é o de quem roda a suíte"

echo
echo "== relatório: parity_report escreve o resumo em Markdown =="
rep_dir="$TEST_TMP/report"
run_case "$rep_dir" "parity_case igual_1 '$rep_dir/dir' 'echo a' 'echo a'; parity_case igual_2 '$rep_dir/dir' 'echo b' 'echo b'; parity_case dif_1 '$rep_dir/dir' 'echo a' 'echo c' || true; parity_report '$rep_dir/relatorio.md'"
rep_text="$(file_of "$rep_dir/relatorio.md")"
assert_contains "$rep_text" "Casos: 3" "o relatório tem o total de casos"
assert_contains "$rep_text" "Iguais: 2" "o relatório tem o total de iguais"
assert_contains "$rep_text" "Diferentes: 1" "o relatório tem o total de diferentes"
assert_contains "$rep_text" "Commit: $(git -C "$ROOT_DIR" rev-parse HEAD)" "o relatório tem o commit (git rev-parse HEAD)"
assert_contains "$rep_text" "Data: " "o relatório tem a data"
assert_contains "$rep_text" "dif_1" "o relatório cita o caso diferente"
assert_contains "$rep_text" "| igual_1 | igual |" "o relatório lista cada caso com o resultado"

echo
echo "== helper do binário (tests/nick_bin.sh): nick_test_bin compila e imprime o caminho do nick =="
assert_eq "# shellcheck shell=bash" "$(head -n1 "$NICK_BIN_SH" 2> /dev/null || true)" "a 1ª linha de tests/nick_bin.sh é a diretiva '# shellcheck shell=bash' (sem shebang)"
assert_eq "sem bit de execução" "$([ -e "$NICK_BIN_SH" ] && [ ! -x "$NICK_BIN_SH" ] && echo 'sem bit de execução' || echo 'executável ou inexistente')" "tests/nick_bin.sh existe e não tem bit de execução"
bin_dir="$TEST_TMP/nick_bin"
mkdir -p "$bin_dir/min_bin"
# PATH mínimo, sem nenhum cargo: só o que o helper usa antes de procurar o cargo.
for tool in bash dirname; do
  ln -s "$(command -v "$tool")" "$bin_dir/min_bin/$tool"
done
bin_rc=0
env PATH="$bin_dir/min_bin" bash -c "source '$NICK_BIN_SH'; nick_test_bin" > "$bin_dir/no_cargo.out" 2> "$bin_dir/no_cargo.err" < /dev/null || bin_rc=$?
assert_eq "1" "$bin_rc" "sem cargo no PATH: retorna 1"
assert_eq "Erro: o cargo não foi encontrado no PATH. A suíte Rust do nick (nick/) precisa dele: instale o Rust (rustup) e rode de novo." "$(file_of "$bin_dir/no_cargo.err")" "sem cargo no PATH: a mesma mensagem do nick/tests/test_cargo.sh"
assert_eq "" "$(file_of "$bin_dir/no_cargo.out")" "sem cargo no PATH: nada no stdout"
if command -v cargo > /dev/null 2>&1; then
  bin_rc=0
  bin_path="$(cd "$TEST_TMP" && bash -c "source '$NICK_BIN_SH'; nick_test_bin" < /dev/null)" || bin_rc=$?
  assert_eq "0" "$bin_rc" "com cargo: retorna 0"
  assert_eq "absoluto" "$(case "$bin_path" in /*) echo absoluto ;; *) echo "relativo: $bin_path" ;; esac)" "com cargo (de outro cwd): imprime um caminho absoluto"
  assert_eq "nick" "$(basename "$bin_path")" "com cargo: o caminho é o do binário nick"
  assert_eq "nick $(cd "$ROOT_DIR/nick" && cargo pkgid 2> /dev/null | sed 's/.*[#@]//')" "$("$bin_path" --version 2> /dev/null | cut -d' ' -f1-2 || true)" "com cargo: o binário roda (nick --version) e é o deste checkout"
else
  echo "  PULADO: sem cargo no PATH (o make test exige o cargo)"
fi

echo
echo "== shellcheck -x na ferramenta e nesta suíte =="
if command -v shellcheck > /dev/null 2>&1; then
  for checked in "$PARITY_SH" "$NICK_BIN_SH" "$SCRIPT_DIR/test_parity_tool.sh"; do
    sc_rc=0
    sc_out="$(shellcheck -x "$checked" 2>&1)" || sc_rc=$?
    assert_eq "0" "$sc_rc" "shellcheck -x limpo: $(basename "$checked")${sc_out:+ — $sc_out}"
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

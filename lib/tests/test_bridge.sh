#!/usr/bin/env bash
#
# test_bridge: testes em bash puro (sem framework) de lib/config/bridge.sh (NS-77), o lado bash da
# ponte da configuração: o bin/nick-agent lê o .nick/nick.conf chamando o binário nick
# (`nick __bridge config load|legacy-check`) e só atribui o que o protocolo permite. Os casos usam
# o nick deste checkout (tests/nick_bin.sh, compilado uma vez) e binários falsos, gerados no
# TEST_TMP, que respondem fora do protocolo. Cada caso roda num bash -c separado; nada é escrito
# no repositório. Achada pelo tests/run_all.sh (make test) sozinha.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
CONFIG_SH="$ROOT_DIR/lib/config/config.sh"
KEYS_SH="$ROOT_DIR/lib/config/keys.sh"
BRIDGE_SH="$ROOT_DIR/lib/config/bridge.sh"

failures=0

# Diretório-base temporário único da suíte: cada caso usa um subdiretório dele, e nada é
# escrito dentro do repositório.
TEST_TMP="$(mktemp -d)"
trap 'rm -rf "$TEST_TMP"' EXIT

# shellcheck source=SCRIPTDIR/assert.sh
source "$SCRIPT_DIR/assert.sh"
# shellcheck source=SCRIPTDIR/../../tests/nick_bin.sh
source "$ROOT_DIR/tests/nick_bin.sh"

# code_lines <file>: imprime as linhas de <file> que não são comentário de linha inteira.
code_lines() {
  grep -vE '^[[:space:]]*#' "$1" || true
}

# file_of <path>: o conteúdo de <path>, ou vazio se não existir.
file_of() {
  cat "$1" 2> /dev/null || true
}

NICK_BIN_PATH="$(nick_test_bin)"

# LOADER_SH: a biblioteca da configuração com as chaves do nick registradas e a ponte, como o
# bin/nick-agent carrega.
LOADER_SH="$TEST_TMP/loader.sh"
cat > "$LOADER_SH" << EOF
source '$CONFIG_SH'
source '$KEYS_SH'
source '$BRIDGE_SH'
config_register_nick_keys
EOF

# O binário falso: imprime FAKE_OUT (com printf %b, para \r e afins), escreve FAKE_ERR no stderr e
# sai com FAKE_RC; grava o argv em FAKE_ARGV.
FAKE_NICK="$TEST_TMP/fake_nick"
cat > "$FAKE_NICK" << 'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$*" > "${FAKE_ARGV:-/dev/null}"
printf '%b' "${FAKE_OUT:-}"
printf '%b' "${FAKE_ERR:-}" >&2
exit "${FAKE_RC:-0}"
FAKE
chmod +x "$FAKE_NICK"

# run_load <case_dir> <nick_bin> <file> [setup] [shell_options]: num bash separado, com
# [shell_options] (padrão: set -euo pipefail; ":" roda sem set -e), dá source em LOADER_SH, roda
# [setup], chama config_bridge_load <nick_bin> <file> (stdout em <case_dir>/out, stderr em
# <case_dir>/err, código em <case_dir>/rc) e grava em <case_dir>/values as chaves STACK_DESCRIPTION,
# JIRA_URL, SENTRY_ENABLED e TDD_ENABLED ("<unset>" se não definida) e o PATH, separados por '|',
# e "depois" (o shell seguiu).
run_load() {
  local case_dir="$1" nick_bin="$2" file="$3" setup="${4:-:}" shell_options="${5:-set -euo pipefail}"
  mkdir -p "$case_dir"
  timeout 10 bash -c "$shell_options; source '$LOADER_SH'; $setup; t_rc=0; config_bridge_load '$nick_bin' '$file' > '$case_dir/out' 2> '$case_dir/err' || t_rc=\$?; printf '%s' \"\$t_rc\" > '$case_dir/rc'; printf '%s|%s|%s|%s|%s|depois' \"\${STACK_DESCRIPTION-<unset>}\" \"\${JIRA_URL-<unset>}\" \"\${SENTRY_ENABLED-<unset>}\" \"\${TDD_ENABLED-<unset>}\" \"\$PATH\" > '$case_dir/values'" < /dev/null 2> /dev/null || true
}

echo "== carga limpa: source de bridge.sh só define funções config_bridge_, sem imprimir nada =="
clean_dir="$TEST_TMP/clean"
mkdir -p "$clean_dir"
timeout 5 bash --norc --noprofile -c "source '$CONFIG_SH'; compgen -v | sort > '$clean_dir/vars_before'; declare -F | sort > '$clean_dir/funcs_before'; source '$BRIDGE_SH' > '$clean_dir/out' 2>&1; compgen -v | sort > '$clean_dir/vars_after'; declare -F | sort > '$clean_dir/funcs_after'" < /dev/null || true
clean_bash_vars='_|BASH_.*|COLUMNS|LINES|FUNCNAME|LINENO|PIPESTATUS'
assert_eq "" "$(file_of "$clean_dir/out")" "source lib/config/bridge.sh não imprime nada"
assert_eq "" "$(comm -13 "$clean_dir/vars_before" "$clean_dir/vars_after" 2> /dev/null | grep -vxE "$clean_bash_vars" || true)" "source lib/config/bridge.sh não cria nenhuma variável"
assert_eq "config_bridge_legacy_check config_bridge_load" "$(comm -13 "$clean_dir/funcs_before" "$clean_dir/funcs_after" 2> /dev/null | sed 's/^declare -f //' | paste -sd ' ' - || true)" "source lib/config/bridge.sh só cria config_bridge_legacy_check e config_bridge_load"

echo
echo "== estrutura do arquivo (sem shebang, sem bit de execução, sem set/exit/source/eval) =="
assert_eq "# shellcheck shell=bash" "$(head -n1 "$BRIDGE_SH" 2> /dev/null || true)" "a 1ª linha é a diretiva '# shellcheck shell=bash' (sem shebang)"
assert_eq "sem bit de execução" "$([ -e "$BRIDGE_SH" ] && [ ! -x "$BRIDGE_SH" ] && echo 'sem bit de execução' || echo 'executável ou inexistente')" "lib/config/bridge.sh existe e não tem bit de execução"
bridge_code="$(code_lines "$BRIDGE_SH" 2> /dev/null || true)"
assert_eq "" "$(grep -nE '(^|[;&|[:space:]])set[[:space:]]+[-+]' <<< "$bridge_code" || true)" "nenhum set -e/set -o (nem outro set) fora de comentário"
assert_eq "" "$(grep -nwE 'exit|source|eval' <<< "$bridge_code" || true)" "nenhum exit, source ou eval fora de comentário"

echo
echo "== config_bridge_load com o nick deste checkout: atribui as chaves lidas, os avisos passam direto =="
real_dir="$TEST_TMP/real"
mkdir -p "$real_dir"
# Aspas simples intencionais: o $(...) e a crase são texto do arquivo, não comandos daqui.
# shellcheck disable=SC2016
printf '%s\n' 'STACK_DESCRIPTION="a $(touch '"$real_dir"'/marker) `x` \ b"' 'JIRA_URL="1"' 'JIRA_URL="2"' 'SENTRY_ENABLED="sim"' > "$real_dir/nick.conf"
printf 'TDD_ENABLED="a\rb"\n' >> "$real_dir/nick.conf"
run_load "$real_dir/case" "$NICK_BIN_PATH" "$real_dir/nick.conf" "TDD_ENABLED=antes"
assert_eq "0" "$(file_of "$real_dir/case/rc")" "retorna 0"
assert_eq "a \$(touch $real_dir/marker) \`x\` \\ b|2|sim|a"$'\r'"b|$PATH|depois" "$(file_of "$real_dir/case/values")" "valores literais (\$(...), crase, \\, \\r), a última linha vence, o PATH fica igual"
assert_not_exists "$real_dir/marker" "nada do valor é executado"
assert_eq "" "$(file_of "$real_dir/case/out")" "nada no stdout"
assert_contains "$(file_of "$real_dir/case/err")" "Aviso: $real_dir/nick.conf:4: valor \"sim\" inválido para SENTRY_ENABLED" "o aviso de valor do binário passa direto para o stderr"
assert_contains "$(file_of "$real_dir/case/err")" "Aviso: $real_dir/nick.conf não tem todas as chaves" "o aviso de chave ausente passa direto para o stderr"
: > "$real_dir/empty.conf"
run_load "$real_dir/empty" "$NICK_BIN_PATH" "$real_dir/empty.conf" "STACK_DESCRIPTION=antes"
assert_eq "0" "$(file_of "$real_dir/empty/rc")" "arquivo vazio: retorna 0"
assert_eq "antes|<unset>|<unset>|<unset>|$PATH|depois" "$(file_of "$real_dir/empty/values")" "arquivo vazio: nenhuma chave muda (uma chave ausente fica como estava)"
run_load "$real_dir/missing" "$NICK_BIN_PATH" "$real_dir/nao-existe.conf" "STACK_DESCRIPTION=antes"
assert_eq "1" "$(file_of "$real_dir/missing/rc")" "arquivo que não dá para ler: retorna 1"
assert_eq "antes|<unset>|<unset>|<unset>|$PATH|depois" "$(file_of "$real_dir/missing/values")" "arquivo que não dá para ler: nada atribuído, e o shell segue (sem exit)"
assert_eq "Erro: não consegui ler $real_dir/nao-existe.conf: No such file or directory (os error 2)." "$(file_of "$real_dir/missing/err")" "arquivo que não dá para ler: só a mensagem do binário (código 1 do protocolo)"
FAKE_ARGV="$real_dir/argv" run_load "$real_dir/argv_case" "$FAKE_NICK" "/x/nick.conf"
export -n FAKE_ARGV 2> /dev/null || true
assert_eq "__bridge config load /x/nick.conf" "$(file_of "$real_dir/argv")" "chama <nick_bin> __bridge config load <arquivo>"

echo
echo "== config_bridge_load recusa resposta fora do protocolo, sem atribuir nada =="
# refuse_case <nome> <FAKE_OUT> [FAKE_RC] [FAKE_ERR]: o falso responde isso; a ponte retorna 1, não
# atribui nada (nem a linha válida que veio antes) e imprime a mensagem.
refuse_case() {
  local name="$1" case_dir="$TEST_TMP/refuse_$1"
  FAKE_OUT="$2" FAKE_RC="${3:-0}" FAKE_ERR="${4:-}" run_load "$case_dir" "$FAKE_NICK" "/x/nick.conf" "STACK_DESCRIPTION=antes"
  assert_eq "1" "$(file_of "$case_dir/rc")" "$name: retorna 1"
  assert_eq "antes|<unset>|<unset>|<unset>|$PATH|depois" "$(file_of "$case_dir/values")" "$name: nada atribuído (nem a linha válida de antes) e o shell segue"
}
export FAKE_OUT FAKE_RC FAKE_ERR
unexpected="Erro: o binário nick respondeu algo inesperado na leitura da configuração /x/nick.conf."
refuse_case "chave não registrada" 'JIRA_URL=x\nNAO_REGISTRADA=y\n'
assert_eq "$unexpected" "$(file_of "$TEST_TMP/refuse_chave não registrada/err")" "chave não registrada: a mensagem de resposta inesperada"
refuse_case "PATH" 'JIRA_URL=x\nPATH=/mal\n'
refuse_case "CONFIG_KEYS" 'JIRA_URL=x\nCONFIG_KEYS=y\n'
refuse_case "linha sem =" 'JIRA_URL=x\nqualquer coisa\n'
refuse_case "linha vazia" 'JIRA_URL=x\n\n'
refuse_case "chave repetida" 'JIRA_URL=x\nJIRA_URL=y\n'
refuse_case "nome minúsculo" 'jira_url=x\n'
refuse_case "nome com espaço" 'JIRA_URL =x\n'
assert_eq "$unexpected" "$(file_of "$TEST_TMP/refuse_chave repetida/err")" "chave repetida: a mensagem de resposta inesperada"
refuse_case "código 3" 'JIRA_URL=x\n' 3
assert_eq "Erro: o binário nick falhou na leitura da configuração /x/nick.conf (código 3)." "$(file_of "$TEST_TMP/refuse_código 3/err")" "código ≠ 0 e ≠ 1: a mensagem com o código"
refuse_case "código 1" 'JIRA_URL=x\n' 1 'Erro: do binário.\n'
assert_eq "Erro: do binário." "$(file_of "$TEST_TMP/refuse_código 1/err")" "código 1 (falha do protocolo): só a mensagem do binário"
run_load "$TEST_TMP/no_bin" "$TEST_TMP/nao-existe/nick" "/x/nick.conf" "STACK_DESCRIPTION=antes"
assert_eq "1" "$(file_of "$TEST_TMP/no_bin/rc")" "binário inexistente: retorna 1"
assert_contains "$(file_of "$TEST_TMP/no_bin/err")" "Erro: o binário nick falhou na leitura da configuração /x/nick.conf (código 127)." "binário inexistente: a mensagem com o código"
unset FAKE_OUT FAKE_RC FAKE_ERR

echo
echo "== funciona sem set -e: mesmos valores, avisos e códigos =="
for nose_case in real missing; do
  case "$nose_case" in
    real) nose_file="$real_dir/nick.conf" ;;
    missing) nose_file="$real_dir/nao-existe.conf" ;;
  esac
  run_load "$TEST_TMP/nose_with_$nose_case" "$NICK_BIN_PATH" "$nose_file" "TDD_ENABLED=antes"
  run_load "$TEST_TMP/nose_without_$nose_case" "$NICK_BIN_PATH" "$nose_file" "TDD_ENABLED=antes" ":"
  for part in values err rc; do
    assert_eq "$(file_of "$TEST_TMP/nose_with_$nose_case/$part")" "$(file_of "$TEST_TMP/nose_without_$nose_case/$part")" "$nose_case: o mesmo $part sem set -e"
  done
done
assert_eq "true" "$([ -s "$TEST_TMP/nose_without_real/err" ] && echo true || echo false)" "sem set -e: o caso tem aviso (amostra não vazia)"

echo
echo "== globais escritas: config_bridge_load só escreve as globais das chaves =="
glob_changed="$(timeout 10 bash -c "
source '$LOADER_SH'
declare -A t_snap
t_skip() { case \"\$1\" in _ | BASH_* | BASHPID | FUNCNAME | LINENO | RANDOM | SRANDOM | SECONDS | EPOCH* | PIPESTATUS | t_*) return 0 ;; esac; return 1; }
for t_name in \$(compgen -v); do t_skip \"\$t_name\" || t_snap[\$t_name]=\"\$(declare -p \"\$t_name\")\"; done
config_bridge_load '$NICK_BIN_PATH' '$real_dir/nick.conf' 2> /dev/null
t_changed=()
for t_name in \$(compgen -v); do
  t_skip \"\$t_name\" && continue
  if [ -z \"\${t_snap[\$t_name]+set}\" ] || [ \"\${t_snap[\$t_name]}\" != \"\$(declare -p \"\$t_name\")\" ]; then t_changed+=(\"\$t_name\"); fi
done
for t_name in \"\${!t_snap[@]}\"; do declare -p \"\$t_name\" >/dev/null 2>&1 || t_changed+=(\"\$t_name\"); done
printf '%s\n' \"\${t_changed[@]}\" | LC_ALL=C sort | paste -sd ' ' -
" 2> /dev/null || true)"
assert_eq "JIRA_URL SENTRY_ENABLED STACK_DESCRIPTION TDD_ENABLED" "$glob_changed" "a diferença do declare -p antes e depois é exatamente as chaves do arquivo (nenhuma outra global)"

echo
echo "== config_bridge_legacy_check: o código e a mensagem do binário =="
legacy_dir="$TEST_TMP/legacy"
mkdir -p "$legacy_dir/none" "$legacy_dir/old"
: > "$legacy_dir/old/.nick.conf"
for legacy_case in none old; do
  timeout 10 bash -c "source '$LOADER_SH'; t_rc=0; config_bridge_legacy_check '$NICK_BIN_PATH' '$legacy_dir/$legacy_case' > '$legacy_dir/$legacy_case.out' 2> '$legacy_dir/$legacy_case.err' || t_rc=\$?; printf '%s|depois' \"\$t_rc\"" > "$legacy_dir/$legacy_case.rc" 2> /dev/null || true
done
assert_eq "0|depois" "$(file_of "$legacy_dir/none.rc")" "sem o antigo: retorna 0"
assert_eq "" "$(file_of "$legacy_dir/none.err")$(file_of "$legacy_dir/none.out")" "sem o antigo: nada impresso"
assert_eq "1|depois" "$(file_of "$legacy_dir/old.rc")" "só o antigo: retorna 1, sem exit"
assert_contains "$(file_of "$legacy_dir/old.err")" "Erro: a configuração do projeto agora fica em .nick/nick.conf, e $legacy_dir/old/.nick.conf não é mais lido." "só o antigo: a mensagem do binário passa direto"
FAKE_ARGV="$legacy_dir/argv" timeout 10 bash -c "source '$LOADER_SH'; config_bridge_legacy_check '$FAKE_NICK' '/a b'" > /dev/null 2>&1 || true
assert_eq "__bridge config legacy-check /a b" "$(file_of "$legacy_dir/argv")" "chama <nick_bin> __bridge config legacy-check <dir>"

echo
echo "== shellcheck -x em lib/config/bridge.sh e nesta suíte =="
if command -v shellcheck > /dev/null 2>&1; then
  for checked in "$BRIDGE_SH" "$SCRIPT_DIR/test_bridge.sh"; do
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

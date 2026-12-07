#!/usr/bin/env bash
#
# test_nick_agent: testes em bash puro (sem framework) do bin/nick-agent (NS-33, NS-35), o launcher
# que a casca nick usa pra abrir o claude de um agente: carrega o .nick/nick.conf do cwd pelo
# lib/config/, monta o prompt pela ponte do binário (--render, nick __bridge prompt, NS-78), pega as
# regras e a instrução do claude pela ponte (nick __bridge claude, NS-79), checa e lança a jail pela
# ponte (nick __bridge jail, NS-80), o mesmo caminho do antigo script de linha de comando
# do auto_scrum (removido no NS-75; ver ABOUT.md). Os logs do --render vão pro
# NICK_PROMPT_LOGS_DIR de cada caso (sem ele, o --render recusa). O ai-jail e o claude reais
# nunca são usados: os casos
# põem à frente do PATH os falsos de bin/tests/fixtures/bin/ (os mesmos dos testes Rust da
# casca), e o argv esperado sai dos textos capturados da antiga lib bash da jail antes de ela sair
# (bin/tests/fixtures/jail/, NS-80: options/ e notice/), dos hosts dos MCPs escritos aqui, do
# permissions.json lido do disco e da instrução do NS-41 capturada da antiga lib bash
# (bin/tests/fixtures/argv/aviso_permissao.txt, NS-79), nunca escrito à mão. Cada caso roda com o cwd num projeto temporário:
# nada é escrito no repositório. Achada pelo tests/run_all.sh (make test) sozinha.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/../.." && pwd)"
LAUNCHER="$ROOT_DIR/bin/nick-agent"
NICK_INIT="$ROOT_DIR/bin/nick-init"
CONFIG_SH="$ROOT_DIR/lib/config/config.sh"
KEYS_SH="$ROOT_DIR/lib/config/keys.sh"
# Os textos da jail capturados da antiga lib bash (NS-80) e a lista padrão de hosts do nick.
JAIL_FIXTURES="$SCRIPT_DIR/fixtures/jail"
JAIL_HOSTS_TXT="$ROOT_DIR/nick/src/jail/allow_hosts.txt"
# As regras do claude, embutidas no binário (NS-79): o arquivo lido do disco é o oráculo do --settings.
PERMISSIONS_JSON="$ROOT_DIR/nick/src/claude/permissions.json"
# A instrução do NS-41, capturada da antiga lib bash (claude_permission_notice) antes de ela sair.
NOTICE_FIXTURE="$SCRIPT_DIR/fixtures/argv/aviso_permissao.txt"
FIXTURES_BIN="$SCRIPT_DIR/fixtures/bin"

failures=0

# Diretório-base temporário único da suíte: cada caso usa um subdiretório dele, e nada é
# escrito dentro do repositório.
TEST_TMP="$(mktemp -d)"
trap 'rm -rf "$TEST_TMP"' EXIT

# shellcheck source=SCRIPTDIR/../../lib/tests/assert.sh
source "$ROOT_DIR/lib/tests/assert.sh"

BASH_BIN="$(command -v bash)"
# shellcheck source=SCRIPTDIR/../../tests/nick_bin.sh
source "$ROOT_DIR/tests/nick_bin.sh"
# O nick deste checkout (NS-77): o launcher lê a configuração por ele (NICK_BIN, que o nick sempre
# passa). O run_agent o passa por padrão; UNSET:NICK_BIN ou um NICK_BIN=... dos casos o troca.
NICK_BIN_PATH="$(nick_test_bin)"
# Um UUID e um nome de exemplo, como a casca passa.
SESSION_ID="0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a60"
AGENT_NAME="proj · Dev · NS-1"
USAGE="Uso: nick-agent --check | --jira-url | --jail-requirements | --render <tipo> [respostas] | --session-id <uuid> --name <nome> --type <tipo> --prompt-file <arquivo> | --resume <uuid> --name <nome> --stage <etapa> [--opened-id <id>] (--ticket-id <id> | --epic-id <id>) [--no-jail] | --has-conversation <uuid> | --link-check <uuid>"
# Os 8 tipos de etapa, na ordem do menu de antes com tudo ligado (a mesma do AGENT_TYPES).
ALL_TYPES=(po po_discussion po_jira po_sentry tech_leader tech_leader_jira development review)
# A descrição longa de exemplo (po e tech_leader), com quebra de linha, como a casca a manda.
EDITOR_DESCRIPTION=$'Descrição longa de teste\ncom duas linhas.'
# O prompt de exemplo do lançamento: duas linhas e \n no fim, que o $(cat) tira.
PROMPT_TEXT=$'Prompt de teste\ncom duas linhas.\n\n'
PROMPT_ARG=$'Prompt de teste\ncom duas linhas.'

# code_lines <file>: imprime as linhas de <file> que não são comentário de linha inteira.
code_lines() {
  grep -vE '^[[:space:]]*#' "$1" || true
}

# file_of <path>: o conteúdo de <path>, ou vazio se não existir.
file_of() {
  cat "$1" 2> /dev/null || true
}

# config_lines [KEY="valor"...]: um .nick/nick.conf completo (todas as chaves registradas, vazias,
# então nenhum aviso de chave ausente), com as linhas dadas no lugar das chaves delas.
config_lines() {
  local keys line key skip
  keys="$("$BASH_BIN" -c "source '$CONFIG_SH'; source '$KEYS_SH'; config_register_nick_keys; printf '%s\n' \"\${CONFIG_KEYS[@]}\"")"
  while IFS= read -r key; do
    skip=0
    for line in "$@"; do
      [ "${line%%=*}" = "$key" ] && skip=1
    done
    [ "$skip" -eq 1 ] || printf '%s=""\n' "$key"
  done <<< "$keys"
  if [ "$#" -gt 0 ]; then
    printf '%s\n' "$@"
  fi
}

# new_project <case_dir> [KEY="valor"...]: cria <case_dir>/proj com o .nick/nick.conf de
# config_lines e <case_dir>/home vazio; imprime o caminho do projeto.
new_project() {
  local case_dir="$1"
  shift
  mkdir -p "$case_dir/proj/.nick" "$case_dir/home"
  config_lines "$@" > "$case_dir/proj/.nick/nick.conf"
  printf '%s' "$case_dir/proj"
}

# run_agent <case_dir> <cwd> [VAR=valor...] -- [args...]: roda bash <launcher> [args] com o cwd
# em <cwd>, os logs do --render em <case_dir>/logs (NICK_PROMPT_LOGS_DIR), HOME em
# <case_dir>/home (vazio: as toolchains que a jail monta vêm do home, e o
# resultado não pode depender da máquina), os falsos à frente do PATH, os logs dos falsos em
# <case_dir> (fora do projeto) e sem as variáveis FAKE_*, PLAYWRIGHT_BROWSERS_PATH,
# CLAUDE_CONFIG_DIR (NS-39: --has-conversation a lê) e as chaves da jail do ambiente de quem roda a suíte (dentro da jail, o próprio nick define a
# PLAYWRIGHT_BROWSERS_PATH; mesmo racional de jail_expected_argv). Os [VAR=valor] vêm por
# último, então vencem (ex: um PATH sem o ai-jail falso). Um [UNSET:VAR] tira VAR do ambiente
# do launcher (ex: UNSET:NICK_PROMPT_LOGS_DIR). Grava rc, out e err em <case_dir>.
run_agent() {
  local case_dir="$1" cwd="$2" rc=0 env_args=() unset_args=()
  shift 2
  while [ "$#" -gt 0 ] && [ "$1" != "--" ]; do
    case "$1" in
      UNSET:*) unset_args+=(-u "${1#UNSET:}") ;;
      *) env_args+=("$1") ;;
    esac
    shift
  done
  [ "$#" -gt 0 ] && shift
  local logs_env=(NICK_PROMPT_LOGS_DIR="$case_dir/logs") nick_env=(NICK_BIN="$NICK_BIN_PATH")
  case " ${unset_args[*]} " in
    *" NICK_PROMPT_LOGS_DIR "*) logs_env=() ;;
  esac
  case " ${unset_args[*]} " in
    *" NICK_BIN "*) nick_env=() ;;
  esac
  mkdir -p "$case_dir/home"
  (cd "$cwd" && timeout 10 env "${unset_args[@]}" -u PLAYWRIGHT_BROWSERS_PATH -u FAKE_JAIL_VERSION -u FAKE_CLAUDE_MODE \
    -u JAIL_ENABLED -u JAIL_CLIPBOARD -u JAIL_ALLOW_HOSTS -u JAIL_FORWARD_PORTS -u CLAUDE_CONFIG_DIR \
    HOME="$case_dir/home" PATH="$FIXTURES_BIN:$PATH" FAKE_JAIL_LOG="$case_dir/jail.argv" \
    FAKE_CLAUDE_LOG="$case_dir/claude.argv" FAKE_CLAUDE_ENV="$case_dir/claude.env" \
    FAKE_ORDER_LOG="$case_dir/order" "${logs_env[@]}" "${nick_env[@]}" "${env_args[@]}" "$BASH_BIN" "$LAUNCHER" "$@" < /dev/null \
    > "$case_dir/out" 2> "$case_dir/err") || rc=$?
  echo "$rc" > "$case_dir/rc"
}

# env_pwd <case_dir>: a linha PWD= exata do env que o claude falso gravou (o OLDPWD= também tem o
# caminho, então uma busca por substring passaria com o cwd errado).
env_pwd() {
  grep '^PWD=' "$1/claude.env" 2> /dev/null || true
}

# words_of <valor>: as palavras de <valor> como o read -ra da jail as separa (só a primeira linha,
# por espaço e tab), uma por linha.
words_of() {
  local words=()
  read -ra words <<< "$1" || true
  [ "${#words[@]}" -eq 0 ] || printf '%s\n' "${words[@]}"
}

# joined <separador> <linhas>: as linhas não vazias de <linhas> unidas por <separador>.
joined() {
  awk -v sep="$1" 'NF { printf "%s%s", (n++ ? sep : ""), $0 }' <<< "$2"
}

# jail_notice_of <hosts> <portas>: o aviso da jail ao agente, como o $(...) do launcher o pega (sem
# a quebra final), a partir do texto capturado da antiga lib (notice/, NS-80) do home do caso
# (vazio: sem toolchains nem Playwright): o cenário com ou sem hosts e portas, com os hosts e as
# portas do capturado trocados pelos do caso e o <hosts padrão> pela lista padrão.
jail_notice_of() {
  local hosts ports file text
  hosts="$(joined ', ' "$(words_of "$1")")"
  ports="$(joined ', ' "$(words_of "$2")")"
  file="$JAIL_FIXTURES/notice/toolchains-sem_hosts-$([ -n "$hosts" ] && echo com || echo sem)_portas-$([ -n "$ports" ] && echo com || echo sem)_playwright-sem.txt"
  text="$(cat "$file")"
  text="${text/<hosts padrão>/"$(joined ', ' "$(default_hosts)")"}"
  text="${text/mcp.atlassian.com, mcp.sentry.dev/"$hosts"}"
  text="${text/54320, 6379/"$ports"}"
  printf '%s' "$text"
}

# jail_options_of <clipboard> <hosts> <portas>: as opções do ai-jail, uma por linha, a partir do
# texto capturado da antiga lib (options/<nível>_nada.txt, NS-80: o home do caso é vazio): a linha
# <hosts padrão> vira os --allow-host dos hosts do caso e depois os da lista padrão, e as portas vêm
# no fim, um --forward-port cada.
jail_options_of() {
  local level host port
  case "$1" in
    "") level=vazio ;;
    medio | restrito | brando) level="$1" ;;
    *) level=xyz ;;
  esac
  while IFS= read -r line; do
    if [ "$line" = "<hosts padrão>" ]; then
      while IFS= read -r host; do
        [ -n "$host" ] && printf '%s\n' --allow-host "$host"
      done < <(words_of "$2 $(default_hosts | tr '\n' ' ')")
    else
      printf '%s\n' "$line"
    fi
  done < "$JAIL_FIXTURES/options/${level}_nada.txt"
  while IFS= read -r port; do
    [ -n "$port" ] && printf '%s\n' --forward-port "$port"
  done < <(words_of "$3")
  return 0
}

# default_hosts: os hosts da lista padrão do nick (nick/src/jail/allow_hosts.txt), um por linha, sem
# comentário nem linha em branco, na ordem do arquivo.
default_hosts() {
  sed 's/#.*//' "$JAIL_HOSTS_TXT" | awk 'NF { print $1 }'
}

# permission_notice <case_dir>: a instrução de não contornar uma recusa (NS-41), lida do fixture
# capturado da antiga lib bash (NS-79): nenhum texto dela copiado nesta suíte, e o Rust nunca é
# conferido contra ele mesmo. O <case_dir> não muda nada (a instrução é fixa).
permission_notice() {
  cat "$NOTICE_FIXTURE"
}

# hosts_of <case_dir> <jira> <sentry> <allow_hosts>: os hosts extras como o launcher os monta: os
# dos MCPs (só com "true" exato; Jira, depois Sentry, literais: a ordem fixa da antiga
# jail_mcp_hosts), um espaço e os do JAIL_ALLOW_HOSTS. O <case_dir> não muda nada.
hosts_of() {
  local mcp=()
  [ "$2" = "true" ] && mcp+=(mcp.atlassian.com auth.atlassian.com api.media.atlassian.com)
  [ "$3" = "true" ] && mcp+=(mcp.sentry.dev)
  printf '%s %s' "${mcp[*]}" "$4"
}

# expected_claude_argv <case_dir> <jail> <hosts> <ports> [type]: o argv que o claude falso deve
# receber, um por linha: as regras de deny/ask inline, --permission-mode auto (só com [type]
# development), um --append-system-prompt sempre (NS-41: a instrução de permissão e, só com <jail>
# "true", uma linha em branco e o aviso da jail), --session-id, --name e o prompt de exemplo
# (PROMPT_ARG) por último. [type] padrão: po_discussion.
expected_claude_argv() {
  local case_dir="$1" jail="$2" hosts="$3" ports="$4" type="${5:-po_discussion}" notice args=()
  args=(--settings "$(cat "$PERMISSIONS_JSON")")
  if [ "$type" = "development" ]; then
    args+=(--permission-mode auto)
  fi
  notice="$(permission_notice "$case_dir")"
  if [ "$jail" = "true" ]; then
    notice+=$'\n\n'"$(jail_notice_of "$hosts" "$ports")"
  fi
  args+=(--append-system-prompt "$notice")
  args+=(--session-id "$SESSION_ID" --name "$AGENT_NAME" "$PROMPT_ARG")
  printf '%s\n' "${args[@]}"
}

# launch_args <case_dir> [type]: grava o prompt de exemplo em <case_dir>/prompt.md (fora do
# projeto) e imprime, um por linha, os argumentos do lançamento: --session-id, --name, --type
# ([type], padrão po_discussion) e --prompt-file. Use com mapfile.
launch_args() {
  local case_dir="$1" type="${2:-po_discussion}"
  mkdir -p "$case_dir"
  printf '%s' "$PROMPT_TEXT" > "$case_dir/prompt.md"
  printf '%s\n' --session-id "$SESSION_ID" --name "$AGENT_NAME" --type "$type" --prompt-file "$case_dir/prompt.md"
}

# launch <case_dir> <cwd> [VAR=valor...] [-- type]: run_agent com os argumentos de launch_args.
launch() {
  local case_dir="$1" cwd="$2" env_args=() type="po_discussion" args
  shift 2
  while [ "$#" -gt 0 ] && [ "$1" != "--" ]; do
    env_args+=("$1")
    shift
  done
  if [ "$#" -gt 1 ]; then
    type="$2"
  fi
  mapfile -t args < <(launch_args "$case_dir" "$type")
  run_agent "$case_dir" "$cwd" "${env_args[@]}" -- "${args[@]}"
}

# expected_jail_argv <case_dir> <clipboard> <hosts> <ports>: o argv que o ai-jail falso deve
# receber: as opções (jail_options_of), o "--" e o claude com o argv de expected_claude_argv.
expected_jail_argv() {
  local case_dir="$1" clipboard="$2" hosts="$3" ports="$4" options
  mapfile -t options < <(jail_options_of "$clipboard" "$hosts" "$ports")
  printf '%s\n' "${options[@]}" -- claude
  expected_claude_argv "$case_dir" true "$hosts" "$ports"
}

# tree_snapshot <dir>: retrato recursivo de <dir> (caminho, tipo, tamanho, mtime e o md5 de cada
# arquivo), pra provar que nada mudou nele.
tree_snapshot() {
  (cd "$1" && find . -print0 | LC_ALL=C sort -z | xargs -0 stat -c '%n %F %s %Y' &&
    find . -type f -print0 | LC_ALL=C sort -z | xargs -0 -r md5sum)
}

# claude_command_lines <file>: imprime as linhas de código de <file> que citam claude ou ai-jail
# como palavra solta (um comando), fora as duas linhas do ponto único de lançamento (NS-80, no
# exec_claude): `exec ai-jail "${options[@]}" -- claude "${claude_args[@]}" "$@"` e `exec claude
# "${claude_args[@]}" "$@"`, exatas. claude_* e afins não contam, nem a peça claude da ponte do
# binário (`__bridge claude ...`, NS-79), que é um argumento do nick, nem uma mensagem de erro
# inteira num echo para o stderr (a do A1 cita "o claude", NS-79; a das opções da jail cita "o
# ai-jail", NS-80), cujo único $ é o do caminho do binário sem controle
# (${AGENT_NICK_BIN//[[:cntrl:]]/?}).
claude_command_lines() {
  # Aspas simples intencionais: os ${...} e "$@" são texto do código procurado.
  # shellcheck disable=SC2016
  code_lines "$1" | sed 's|\${AGENT_NICK_BIN//\[\[:cntrl:\]\]/?}|BIN|g' |
    grep -vE '^[[:space:]]*echo "[^"$`]*" >&2$' | sed 's/__bridge claude /__bridge-claude /g' |
    grep -E '(^|[^[:alnum:]_./-])(claude|ai-jail)([^[:alnum:]_./-]|$)' |
    grep -vxE '[[:space:]]*exec ai-jail "\$\{options\[@\]\}" -- claude "\$\{claude_args\[@\]\}" "\$@"' |
    grep -vxE '[[:space:]]*exec claude "\$\{claude_args\[@\]\}" "\$@"' || true
}

hosts_example="docs.example.com"
ports_example="5050 54320"
jail_on_conf=(JAIL_ENABLED='"true"' JAIL_CLIPBOARD='"brando"' JIRA_ENABLED='"true"' SENTRY_ENABLED='"true"' "JAIL_ALLOW_HOSTS=\"$hosts_example\"" "JAIL_FORWARD_PORTS=\"$ports_example\"")

echo "== lançamento com a jail ligada: argv exato do ai-jail e do claude (calculado pela lib) =="
case_dir="$TEST_TMP/jail_on"
proj="$(new_project "$case_dir" "${jail_on_conf[@]}")"
launch "$case_dir" "$proj"
assert_eq "0" "$(file_of "$case_dir/rc")" "jail ligada: o launcher sai com 0 (o claude falso saiu com 0)"
hosts="$(hosts_of "$case_dir" true true "$hosts_example")"
assert_eq "mcp.atlassian.com auth.atlassian.com api.media.atlassian.com mcp.sentry.dev $hosts_example" "$hosts" "guarda: os hosts são os dos MCPs + JAIL_ALLOW_HOSTS"
options_count="$(jail_options_of brando "$hosts" "$ports_example" | grep -c .)"
if [ "$options_count" -gt 13 ] && [ "$(jail_options_of brando "" "" | head -n 1)" = "--no-save-config" ]; then
  echo "  OK: guarda: os textos capturados (options/) foram lidos e geraram $options_count opções (mais que as 13 da base)"
else
  echo "  FAIL: guarda: as opções geraram só $options_count opções (os textos de $JAIL_FIXTURES não foram lidos?)"
  failures=$((failures + 1))
fi
assert_contains "$(jail_notice_of "x.io" "1")" "e também: x.io;" "guarda: o aviso capturado (notice/) foi lido, com os hosts do caso"
assert_eq "$(expected_jail_argv "$case_dir" brando "$hosts" "$ports_example")" "$(file_of "$case_dir/jail.argv")" \
  "o ai-jail recebe as opções da jail (brando, MCPs + JAIL_ALLOW_HOSTS, portas), --, claude --settings <regras> --append-system-prompt <instrução + aviso da jail> --session-id <uuid> --name <nome> <prompt>"
assert_eq "$(expected_claude_argv "$case_dir" true "$hosts" "$ports_example")" "$(file_of "$case_dir/claude.argv")" \
  "o claude falso recebe exatamente o que vem depois do --"
jail_argv="$(file_of "$case_dir/jail.argv")"
for expected_opt in --display --allow-host mcp.atlassian.com mcp.sentry.dev "$hosts_example" --forward-port 54320; do
  assert_contains "$jail_argv" "$expected_opt" "o argv do ai-jail tem $expected_opt"
done
assert_eq "ai-jail -- true"$'\n'"ai-jail"$'\n'"claude" "$(file_of "$case_dir/order")" "a checagem (-- true), depois o lançamento pelo ai-jail e só então o claude"
assert_contains "$(file_of "$case_dir/out")" "Jail (ai-jail): ativa" "o aviso de jail_print_status aparece no terminal do agente"
assert_eq "PWD=$proj" "$(env_pwd "$case_dir")" "o claude roda com o cwd no projeto"
assert_eq "$PROMPT_ARG" "$(tail -n 2 "$case_dir/claude.argv" 2> /dev/null || true)" "o último argumento do claude é o prompt (o conteúdo do --prompt-file sem os \\n do fim)"
assert_not_contains "$(file_of "$case_dir/claude.argv")" "--permission-mode" "po_discussion: o claude não recebe --permission-mode"
# NS-50: o --settings desliga o segundo plano do claude (a troca de sessão no meio da conversa).
assert_contains "$(file_of "$case_dir/claude.argv")" '"disableAgentView": true' "o --settings leva \"disableAgentView\": true (NS-50)"

echo
echo "== lançamento com a jail desligada: o ai-jail não é chamado =="
case_dir="$TEST_TMP/jail_off"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"' JIRA_ENABLED='"true"' "JAIL_ALLOW_HOSTS=\"$hosts_example\"")"
launch "$case_dir" "$proj"
assert_eq "0" "$(file_of "$case_dir/rc")" "jail desligada: o launcher sai com 0"
assert_eq "$(expected_claude_argv "$case_dir" false "" "")" "$(file_of "$case_dir/claude.argv")" \
  "jail desligada: claude --settings <regras> --append-system-prompt <instrução> --session-id <uuid> --name <nome> <prompt>"
assert_not_exists "$case_dir/jail.argv" "jail desligada: nenhum lançamento pelo ai-jail"
assert_eq "claude" "$(file_of "$case_dir/order")" "jail desligada: o ai-jail não é chamado nem pra checar"
assert_contains "$(file_of "$case_dir/out")" "Jail (ai-jail): desligada" "jail desligada: o aviso de jail_print_status"
assert_eq "PWD=$proj" "$(env_pwd "$case_dir")" "jail desligada: o claude roda com o cwd no projeto"
assert_eq "$PROMPT_ARG" "$(tail -n 2 "$case_dir/claude.argv" 2> /dev/null || true)" "jail desligada: o último argumento é o prompt"
for jail_value in TRUE '' sim; do
  case_dir="$TEST_TMP/jail_value_${jail_value:-vazio}"
  proj="$(new_project "$case_dir" "JAIL_ENABLED=\"$jail_value\"")"
  launch "$case_dir" "$proj"
  assert_not_exists "$case_dir/jail.argv" "JAIL_ENABLED=\"$jail_value\": só \"true\" exato liga a jail"
  assert_eq "$(expected_claude_argv "$case_dir" false "" "")" "$(file_of "$case_dir/claude.argv")" "JAIL_ENABLED=\"$jail_value\": o argv da jail desligada"
done

# Com a jail desligada, um JAIL_FORWARD_PORTS ou JAIL_ALLOW_HOSTS inválido não importa (o
# jail_check não valida o que não vai usar): o agente abre, direto.
for off_bad in 'JAIL_FORWARD_PORTS="abc 70000"' 'JAIL_ALLOW_HOSTS="https://x.io"' 'JAIL_CLIPBOARD="xyz"'; do
  case_dir="$TEST_TMP/jail_off_bad_$(printf '%s' "$off_bad" | md5sum | cut -c1-8)"
  proj="$(new_project "$case_dir" JAIL_ENABLED='"false"' "$off_bad")"
  launch "$case_dir" "$proj"
  assert_eq "0" "$(file_of "$case_dir/rc")" "jail desligada com $off_bad: o launcher sai com 0$(file_of "$case_dir/err")"
  assert_eq "claude" "$(file_of "$case_dir/order")" "jail desligada com $off_bad: só o claude, direto"
done

echo
echo "== regras do claude: uma ponte que falha ou devolve vazio sai com 1 e nada é lançado (A1, NS-79) =="
# As regras estão embutidas no binário (nick/src/claude/permissions.json): ausentes ou vazias, o
# build quebra. Em execução, o launcher trata a ponte (nick __bridge claude settings) que falha ou
# devolve vazio como erro. Um NICK_BIN falso repassa tudo ao binário real, menos essa operação.
rules_dir="$TEST_TMP/rules_bridge"
mkdir -p "$rules_dir"
# rules_bin <modo> <arquivo>: grava em <arquivo> o NICK_BIN falso do <modo> (fail: stderr e código 1;
# empty: nada e código 0; spaces: só espaços e código 0).
rules_bin() {
  cat > "$2" << FAKE
#!/usr/bin/env bash
if [ "\$#" -eq 3 ] && [ "\$1 \$2 \$3" = "__bridge claude settings" ]; then
  case "$1" in
    fail) echo "falha da ponte de teste" >&2; exit 1 ;;
    empty) exit 0 ;;
    spaces) printf ' \t\n\n'; exit 0 ;;
  esac
fi
exec '$NICK_BIN_PATH' "\$@"
FAKE
  chmod +x "$2"
}
rules_error() {
  printf '%s\n' "Erro: regras de permissão do Claude Code não encontradas ou ilegíveis: $1 __bridge claude settings" "O nick não abre o claude sem essas regras."
}
for rules_case in fail empty spaces; do
  rules_fake="$rules_dir/nick_$rules_case"
  rules_bin "$rules_case" "$rules_fake"
  for rules_mode in launch check; do
    case_dir="$TEST_TMP/rules_${rules_case}_$rules_mode"
    proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
    if [ "$rules_mode" = "launch" ]; then
      launch "$case_dir" "$proj" NICK_BIN="$rules_fake"
    else
      run_agent "$case_dir" "$proj" NICK_BIN="$rules_fake" -- --check
    fi
    label="ponte das regras: $rules_case ($rules_mode)"
    assert_eq "1" "$(file_of "$case_dir/rc")" "$label: sai com 1"
    if [ "$rules_case" = "fail" ]; then
      assert_eq "falha da ponte de teste" "$(file_of "$case_dir/err")" "$label: o stderr é o da ponte, sem outra mensagem"
    else
      assert_eq "$(rules_error "$rules_fake")" "$(file_of "$case_dir/err")" "$label: o erro do A1, exato, citando a ponte"
    fi
    assert_eq "" "$(file_of "$case_dir/out")" "$label: nada no stdout"
    assert_eq "" "$(file_of "$case_dir/order")" "$label: nem o ai-jail nem o claude"
    assert_not_exists "$case_dir/claude.argv" "$label: o claude falso não é chamado"
  done
done
# Com a jail ligada, o mesmo: nem o lançamento pelo ai-jail.
case_dir="$TEST_TMP/rules_empty_jail"
proj="$(new_project "$case_dir" JAIL_ENABLED='"true"')"
launch "$case_dir" "$proj" NICK_BIN="$rules_dir/nick_empty"
assert_eq "1" "$(file_of "$case_dir/rc")" "ponte das regras vazia, jail ligada: sai com 1"
assert_not_contains "$(file_of "$case_dir/order")" "claude" "ponte das regras vazia, jail ligada: o claude não é lançado"
assert_not_exists "$case_dir/claude.argv" "ponte das regras vazia, jail ligada: o claude falso não é chamado"
# O caminho do binário vai para o terminal: um caractere de controle vira "?".
rules_ctl_dir="$rules_dir/a"$'\e'"b"
mkdir -p "$rules_ctl_dir"
rules_bin empty "$rules_ctl_dir/nick"
case_dir="$TEST_TMP/rules_control_char"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
run_agent "$case_dir" "$proj" NICK_BIN="$rules_ctl_dir/nick" -- --check
assert_eq "$(rules_error "$rules_dir/a?b/nick")" "$(file_of "$case_dir/err")" "ponte das regras vazia: o ESC do caminho do binário vira '?'"
# Controle positivo: o falso que repassa a operação abre o agente.
rules_bin pass "$rules_dir/nick_pass"
case_dir="$TEST_TMP/rules_control"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
launch "$case_dir" "$proj" NICK_BIN="$rules_dir/nick_pass"
assert_eq "0|claude" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/order")" "controle positivo: o NICK_BIN falso que repassa as regras abre o claude"
assert_eq "$(expected_claude_argv "$case_dir" false "" "")" "$(file_of "$case_dir/claude.argv")" "controle positivo: o argv de sempre"

echo
echo "== a ponte da jail (NS-80): opções que não vêm do binário nunca lançam o ai-jail; uma operação que falha sai com 1 =="
# Com a jail ligada, o ai-jail só é lançado com as opções da ponte (nick __bridge jail options,
# cada uma seguida de um NUL), e a primeira tem de ser --no-save-config: sem isso ele rodaria só
# com a configuração global dele, talvez com o token do GitHub. Um NICK_BIN falso repassa tudo ao
# binário real, menos a operação do caso.
jail_bridge_dir="$TEST_TMP/jail_bridge"
mkdir -p "$jail_bridge_dir"
# jail_bin <operação> <modo> <arquivo>: grava em <arquivo> o NICK_BIN falso que, na <operação> da
# peça jail, faz o <modo> (fail: stderr e código 1; empty: nada e código 0; garbage: opções sem
# o --no-save-config na frente, com NUL; lines: as opções reais uma por linha, sem NUL; pass:
# repassa).
jail_bin() {
  cat > "$3" << FAKE
#!/usr/bin/env bash
if [ "\$1 \$2 \$3" = "__bridge jail $1" ]; then
  case "$2" in
    fail) echo "falha da ponte da jail de teste" >&2; exit 1 ;;
    empty) exit 0 ;;
    garbage) printf '%s\\0' --clean --allow-host x.io; exit 0 ;;
    lines) '$NICK_BIN_PATH' "\$@" | tr '\\0' '\\n'; exit 0 ;;
  esac
fi
exec '$NICK_BIN_PATH' "\$@"
FAKE
  chmod +x "$3"
}
jail_options_error() {
  printf '%s\n' "Erro: as opções da jail (ai-jail) não vieram do binário nick: $1 __bridge jail options" "O nick não abre o agente sem elas."
}
for jb_case in empty garbage lines fail; do
  jb_fake="$jail_bridge_dir/nick_options_$jb_case"
  jail_bin options "$jb_case" "$jb_fake"
  case_dir="$TEST_TMP/jail_bridge_options_$jb_case"
  proj="$(new_project "$case_dir" JAIL_ENABLED='"true"')"
  launch "$case_dir" "$proj" NICK_BIN="$jb_fake"
  label="ponte das opções da jail: $jb_case"
  assert_eq "1" "$(file_of "$case_dir/rc")" "$label: sai com 1"
  if [ "$jb_case" = "fail" ]; then
    assert_eq "falha da ponte da jail de teste" "$(file_of "$case_dir/err")" "$label: o stderr é o da ponte, sem outra mensagem"
  else
    assert_eq "$(jail_options_error "$jb_fake")" "$(file_of "$case_dir/err")" "$label: o erro das opções, exato, citando a ponte"
  fi
  assert_eq "ai-jail -- true" "$(file_of "$case_dir/order")" "$label: só a checagem roda; nem o lançamento pelo ai-jail nem o claude"
  assert_not_exists "$case_dir/jail.argv" "$label: o ai-jail falso não é lançado"
  assert_not_exists "$case_dir/claude.argv" "$label: o claude falso não é chamado"
done
# O caminho do binário vai para o terminal: um caractere de controle vira "?".
jb_ctl_dir="$jail_bridge_dir/a"$'\e'"b"
mkdir -p "$jb_ctl_dir"
jail_bin options empty "$jb_ctl_dir/nick"
case_dir="$TEST_TMP/jail_bridge_options_control"
proj="$(new_project "$case_dir" JAIL_ENABLED='"true"')"
launch "$case_dir" "$proj" NICK_BIN="$jb_ctl_dir/nick"
assert_eq "$(jail_options_error "$jail_bridge_dir/a?b/nick")" "$(file_of "$case_dir/err")" "ponte das opções vazia: o ESC do caminho do binário vira '?'"
# Com a jail desligada, a ponte das opções nem é chamada: o claude abre direto.
case_dir="$TEST_TMP/jail_bridge_options_off"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
launch "$case_dir" "$proj" NICK_BIN="$jail_bridge_dir/nick_options_empty"
assert_eq "0|claude" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/order")" "ponte das opções vazia, jail desligada: o claude abre direto"
# Cada outra operação da peça jail que falha: sai com 1, com o stderr dela, e nada é lançado.
for jb_op in mcp-hosts check status notice; do
  jb_fake="$jail_bridge_dir/nick_${jb_op}_fail"
  jail_bin "$jb_op" fail "$jb_fake"
  case_dir="$TEST_TMP/jail_bridge_${jb_op}_fail"
  proj="$(new_project "$case_dir" JAIL_ENABLED='"true"')"
  launch "$case_dir" "$proj" NICK_BIN="$jb_fake"
  label="ponte da jail: $jb_op que falha"
  assert_eq "1" "$(file_of "$case_dir/rc")" "$label: sai com 1"
  assert_contains "$(file_of "$case_dir/err")" "falha da ponte da jail de teste" "$label: o stderr da ponte"
  assert_not_contains "$(file_of "$case_dir/order")" "claude" "$label: o claude não é lançado"
  assert_not_exists "$case_dir/jail.argv" "$label: o ai-jail não lança o agente"
  assert_not_exists "$case_dir/claude.argv" "$label: o claude falso não é chamado"
done
# Controle positivo: o falso que repassa abre o agente pelo ai-jail, com o argv de sempre.
jail_bin options pass "$jail_bridge_dir/nick_pass"
case_dir="$TEST_TMP/jail_bridge_control"
proj="$(new_project "$case_dir" JAIL_ENABLED='"true"')"
launch "$case_dir" "$proj" NICK_BIN="$jail_bridge_dir/nick_pass"
assert_eq "0|ai-jail -- true"$'\n'"ai-jail"$'\n'"claude" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/order")" "controle positivo: o NICK_BIN falso que repassa as opções abre o agente pelo ai-jail"
assert_eq "$(expected_jail_argv "$case_dir" "" " " "")" "$(file_of "$case_dir/jail.argv")" "controle positivo: o argv de sempre"

echo
echo "== dois projetos: cada execução usa a configuração do próprio cwd =="
case_a="$TEST_TMP/two_a"
case_b="$TEST_TMP/two_b"
proj_a="$(new_project "$case_a" JAIL_ENABLED='"true"' "JAIL_ALLOW_HOSTS=\"a.example.com\"")"
proj_b="$(new_project "$case_b" JAIL_ENABLED='"false"' "JAIL_ALLOW_HOSTS=\"b.example.com\"")"
launch "$case_a" "$proj_a"
launch "$case_b" "$proj_b"
assert_eq "0|0" "$(file_of "$case_a/rc")|$(file_of "$case_b/rc")" "os dois projetos: o launcher sai com 0"
assert_eq "$(expected_jail_argv "$case_a" "" " a.example.com" "")" "$(file_of "$case_a/jail.argv")" "projeto A (jail ligada): o ai-jail recebe os hosts de A"
assert_not_contains "$(file_of "$case_a/jail.argv")" "b.example.com" "projeto A: nada da configuração de B"
assert_not_exists "$case_b/jail.argv" "projeto B (jail desligada): o ai-jail não é chamado"
assert_eq "$(expected_claude_argv "$case_b" false "" "")" "$(file_of "$case_b/claude.argv")" "projeto B: o argv da jail desligada"
assert_eq "PWD=$proj_a" "$(env_pwd "$case_a")" "projeto A: o claude roda no cwd de A"
assert_eq "PWD=$proj_b" "$(env_pwd "$case_b")" "projeto B: o claude roda no cwd de B"

echo
echo "== --check: só valida, imprime as quatro linhas jail=/jira=/sentry=/jira_url= (NS-53) e não grava nada =="
for check_case in "true|jail=true" "false|jail=false" "TRUE|jail=false" "|jail=false"; do
  IFS='|' read -r check_value check_expected <<< "$check_case"
  check_expected="$check_expected"$'\n'"jira=true"$'\n'"sentry=false"$'\n'"jira_url="
  case_dir="$TEST_TMP/check_${check_value:-vazio}"
  proj="$(new_project "$case_dir" "JAIL_ENABLED=\"$check_value\"" JIRA_ENABLED='"true"' "JAIL_ALLOW_HOSTS=\"$hosts_example\"")"
  # Sem .nick/.gitignore, troca/ nem docs/: o lançamento os criaria (config_dir_prepare).
  before="$(tree_snapshot "$proj")"
  run_agent "$case_dir" "$proj" -- --check
  label="--check com JAIL_ENABLED=\"$check_value\""
  assert_eq "0" "$(file_of "$case_dir/rc")" "$label: sai com 0"
  assert_eq "$check_expected" "$(file_of "$case_dir/out")" "$label: o stdout são as quatro linhas, nesta ordem: ${check_expected//$'\n'/ }"
  if [ "$check_value" = "TRUE" ]; then
    assert_contains "$(file_of "$case_dir/err")" "valor \"TRUE\" inválido para JAIL_ENABLED" "$label: o aviso de valor inválido da leitura vai pro stderr, sem mudar o resultado"
  else
    assert_eq "" "$(file_of "$case_dir/err")" "$label: nada no stderr (configuração completa)"
  fi
  assert_not_exists "$case_dir/claude.argv" "$label: o claude falso não é chamado"
  assert_not_exists "$case_dir/jail.argv" "$label: nenhum lançamento pelo ai-jail"
  if [ "$check_value" = "true" ]; then
    assert_eq "ai-jail -- true" "$(file_of "$case_dir/order")" "$label: o ai-jail só recebe a checagem -- true"
  else
    assert_eq "" "$(file_of "$case_dir/order")" "$label: o ai-jail não é chamado"
  fi
  assert_eq "$before" "$(tree_snapshot "$proj")" "$label: nenhum arquivo do projeto muda"
  assert_not_exists "$proj/.nick/.gitignore" "$label: sem .nick/.gitignore criado"
done
case_dir="$TEST_TMP/check_warning"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
grep -v '^STACK_DESCRIPTION=' "$proj/.nick/nick.conf" > "$case_dir/conf" && mv "$case_dir/conf" "$proj/.nick/nick.conf"
run_agent "$case_dir" "$proj" -- --check
assert_eq "0|jail=false"$'\n'"jira=false"$'\n'"sentry=false"$'\n'"jira_url=" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "--check com chave ausente: sai com 0 e o stdout continua só as quatro linhas"
assert_contains "$(file_of "$case_dir/err")" "Aviso: $proj/.nick/nick.conf não tem todas as chaves" "--check com chave ausente: o aviso da leitura vai pro stderr"
# jira=/sentry=: true só com "true" exato (a regra do type_available e do jail_exec).
for flag_case in "true|true|true" "TRUE|false|false" " true|false|false" "|false|false" "false|false|true"; do
  IFS='|' read -r flag_value flag_jira flag_sentry <<< "$flag_case"
  case_dir="$TEST_TMP/check_flags_${flag_value// /_}_$flag_sentry"
  sentry_value="$flag_value"
  [ "$flag_case" = "false|false|true" ] && sentry_value="true"
  proj="$(new_project "$case_dir" JAIL_ENABLED='"false"' "JIRA_ENABLED=\"$flag_value\"" "SENTRY_ENABLED=\"$sentry_value\"")"
  before="$(tree_snapshot "$proj")"
  run_agent "$case_dir" "$proj" -- --check
  assert_eq "0|jail=false"$'\n'"jira=$flag_jira"$'\n'"sentry=$flag_sentry"$'\n'"jira_url=" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "--check com JIRA_ENABLED=\"$flag_value\" e SENTRY_ENABLED=\"$sentry_value\": jira=$flag_jira, sentry=$flag_sentry"
  assert_eq "$before" "$(tree_snapshot "$proj")" "--check com JIRA_ENABLED=\"$flag_value\": nenhum arquivo do projeto muda"
done

# A 4ª linha (NS-53): jira_url=<valor>, o valor literal da JIRA_URL (vazio sem a chave).
# shellcheck disable=SC2016 # o $(id) é literal de propósito: o valor nunca é expandido.
for url_value in 'https://j/browse/' 'https://x  $(id) `id` \n %s b=c' ''; do
  case_dir="$TEST_TMP/check_url_$(printf '%s' "$url_value" | md5sum | cut -c1-8)"
  proj="$(new_project "$case_dir" JAIL_ENABLED='"false"' "JIRA_URL=\"$url_value\"")"
  run_agent "$case_dir" "$proj" -- --check
  assert_eq "0|jail=false"$'\n'"jira=false"$'\n'"sentry=false"$'\n'"jira_url=$url_value" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "--check com JIRA_URL=\"$url_value\": a 4ª linha é jira_url= com o valor literal"
  assert_eq "" "$(file_of "$case_dir/err")" "--check com JIRA_URL=\"$url_value\": nada no stderr"
done
case_dir="$TEST_TMP/check_url_missing"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
grep -v '^JIRA_URL=' "$proj/.nick/nick.conf" > "$case_dir/conf" && mv "$case_dir/conf" "$proj/.nick/nick.conf"
run_agent "$case_dir" "$proj" -- --check
assert_eq "0|jail=false"$'\n'"jira=false"$'\n'"sentry=false"$'\n'"jira_url=" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "--check sem a chave JIRA_URL: sai com 0 e jira_url= vazio"
assert_contains "$(file_of "$case_dir/err")" '  JIRA_URL=""' "--check sem a chave JIRA_URL: o aviso de chave ausente sugere JIRA_URL=\"\""
# Uma JIRA_URL herdada do ambiente nunca conta: só o arquivo.
run_agent "$case_dir" "$proj" JIRA_URL=https://do-ambiente/ -- --check
assert_contains "$(file_of "$case_dir/out")" $'\n'"jira_url=" "--check com JIRA_URL no ambiente e sem a chave no arquivo: a 4ª linha existe"
assert_not_contains "$(file_of "$case_dir/out")" "do-ambiente" "--check com JIRA_URL no ambiente: o valor do ambiente não conta"

echo
echo "== lançamento: cria o que o config_dir_prepare cria (paridade com o auto_scrum) =="
case_dir="$TEST_TMP/dir_prepare"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
launch "$case_dir" "$proj"
assert_eq "0" "$(file_of "$case_dir/rc")" "dir_prepare: o launcher sai com 0"
assert_eq "*"$'\n'"!.gitignore"$'\n'"!nick.conf" "$(file_of "$proj/.nick/.gitignore")" "o .nick/.gitignore do config_dir_prepare"
assert_exists "$proj/.nick/troca" "a pasta .nick/troca/"
assert_exists "$proj/.nick/docs" "a pasta .nick/docs/"

echo
echo "== sem configuração: sai com 1, aponta o bin/nick-init e não lança nada =="
for mode in check launch render; do
  case_dir="$TEST_TMP/no_conf_$mode"
  mkdir -p "$case_dir/proj"
  if [ "$mode" = "check" ]; then
    run_agent "$case_dir" "$case_dir/proj" -- --check
  elif [ "$mode" = "render" ]; then
    run_agent "$case_dir" "$case_dir/proj" -- --render po_discussion --title "assunto"
  else
    launch "$case_dir" "$case_dir/proj"
  fi
  assert_eq "1" "$(file_of "$case_dir/rc")" "sem .nick/nick.conf ($mode): sai com 1"
  assert_eq "Erro: não há configuração do projeto em $case_dir/proj/.nick/nick.conf. Rode na raiz do projeto: $NICK_INIT" \
    "$(file_of "$case_dir/err")" "sem .nick/nick.conf ($mode): a mensagem do resolve_stack, com o caminho do bin/nick-init"
  assert_eq "" "$(file_of "$case_dir/out")" "sem .nick/nick.conf ($mode): nada no stdout"
  assert_eq "" "$(file_of "$case_dir/order")" "sem .nick/nick.conf ($mode): nem o ai-jail nem o claude"
  assert_not_exists "$case_dir/proj/.nick" "sem .nick/nick.conf ($mode): nada criado no projeto"
  assert_not_exists "$case_dir/logs" "sem .nick/nick.conf ($mode): nenhum log de prompt"
  case_dir="$TEST_TMP/legacy_conf_$mode"
  mkdir -p "$case_dir/proj"
  config_lines > "$case_dir/proj/.nick.conf"
  if [ "$mode" = "check" ]; then
    run_agent "$case_dir" "$case_dir/proj" -- --check
  elif [ "$mode" = "render" ]; then
    run_agent "$case_dir" "$case_dir/proj" -- --render po_discussion --title "assunto"
  else
    launch "$case_dir" "$case_dir/proj"
  fi
  assert_eq "1" "$(file_of "$case_dir/rc")" "só o .nick.conf antigo ($mode): sai com 1"
  assert_contains "$(file_of "$case_dir/err")" "Erro: a configuração do projeto agora fica em .nick/nick.conf, e $case_dir/proj/.nick.conf não é mais lido." \
    "só o .nick.conf antigo ($mode): a mensagem de migração da checagem do antigo"
  assert_eq "" "$(file_of "$case_dir/order")" "só o .nick.conf antigo ($mode): nem o ai-jail nem o claude"
done

echo
echo "== falhas do jail_check: sai com 1, a mensagem cita o .nick/nick.conf e nada é lançado =="
# PATH mínimo, sem nenhum ai-jail (o real pode estar em /usr/bin): só o que o launcher, a lib e
# os falsos usam. O controle positivo, logo abaixo, prova que esse PATH basta.
min_bin="$TEST_TMP/min_bin"
mkdir -p "$min_bin"
for tool in bash dirname basename uname mktemp rm cat env mkdir; do
  ln -s "$(command -v "$tool")" "$min_bin/$tool"
done
ln -s "$FIXTURES_BIN/claude" "$min_bin/claude"
min_with_jail_bin="$TEST_TMP/min_with_jail_bin"
cp -a "$min_bin" "$min_with_jail_bin"
ln -s "$FIXTURES_BIN/ai-jail" "$min_with_jail_bin/ai-jail"
# jail_fail <name> <mode> <message> <env...> -- <config...>: um caso de falha do jail_check.
jail_fail() {
  local name="$1" mode="$2" message="$3" env_args=() conf=() case_dir proj
  shift 3
  while [ "$#" -gt 0 ] && [ "$1" != "--" ]; do
    env_args+=("$1")
    shift
  done
  shift
  conf=("$@")
  case_dir="$TEST_TMP/fail_${name}_$mode"
  proj="$(new_project "$case_dir" "${conf[@]}")"
  if [ "$mode" = "check" ]; then
    run_agent "$case_dir" "$proj" "${env_args[@]}" -- --check
  elif [ "$mode" = "render" ]; then
    run_agent "$case_dir" "$proj" "${env_args[@]}" -- --render po_discussion --title "assunto"
  elif [ "$mode" = "resume" ]; then
    run_agent "$case_dir" "$proj" "${env_args[@]}" -- --resume "$SESSION_ID" --name "$AGENT_NAME" --stage po --ticket-id NS-1
  elif [ "$mode" = "resume_no_jail" ]; then
    run_agent "$case_dir" "$proj" "${env_args[@]}" -- --resume "$SESSION_ID" --name "$AGENT_NAME" --stage po --ticket-id NS-1 --no-jail
  else
    launch "$case_dir" "$proj" "${env_args[@]}"
  fi
  assert_eq "1" "$(file_of "$case_dir/rc")" "$name ($mode): sai com 1"
  assert_contains "$(file_of "$case_dir/err")" "$message" "$name ($mode): o erro do jail_check"
  assert_contains "$(file_of "$case_dir/err")" "$proj/.nick/nick.conf" "$name ($mode): a mensagem cita o .nick/nick.conf do projeto"
  assert_eq "" "$(file_of "$case_dir/out")" "$name ($mode): nada no stdout (nem jail=…)"
  assert_not_exists "$case_dir/claude.argv" "$name ($mode): o claude falso não é chamado"
  assert_not_exists "$case_dir/jail.argv" "$name ($mode): nenhum lançamento pelo ai-jail"
  assert_not_exists "$case_dir/logs" "$name ($mode): nenhum log de prompt"
}
for mode in check launch render resume; do
  jail_fail no_jail "$mode" "ai-jail não encontrado no PATH." PATH="$min_bin" -- JAIL_ENABLED='"true"'
  jail_fail old_version "$mode" "versão do ai-jail não suportada: encontrada 2.14.0" FAKE_JAIL_VERSION=2.14.0 -- JAIL_ENABLED='"true"'
  jail_fail bad_clipboard "$mode" "JAIL_CLIPBOARD=\"xyz\" em" -- JAIL_ENABLED='"true"' JAIL_CLIPBOARD='"xyz"'
  jail_fail bad_host "$mode" "https://x.io" -- JAIL_ENABLED='"true"' JAIL_ALLOW_HOSTS='"https://x.io"'
  jail_fail bad_ports "$mode" "JAIL_FORWARD_PORTS=\"abc 70000\" em" -- JAIL_ENABLED='"true"' JAIL_FORWARD_PORTS='"abc 70000"'
done
# NS-75: a jail que falha no jail_check (ai-jail ausente ou fora da versão) termina o stderr com
# os requisitos da jail (jail_print_requirements), o texto que a casca mostra inteiro no alerta.
for req_fail in no_jail old_version; do
  req_err="$(file_of "$TEST_TMP/fail_${req_fail}_check/err")"
  assert_contains "$req_err" "Requisitos da jail (JAIL_ENABLED=\"true\") — sistema detectado:" "$req_fail (check): o stderr traz o cabeçalho dos requisitos da jail"
  assert_contains "$req_err" "Depois de instalar, confira com: ai-jail --dry-run claude" "$req_fail (check): o stderr traz os requisitos até o fim"
done
assert_contains "$(file_of "$TEST_TMP/fail_no_jail_check/err")" "[falta] ai-jail  →  " "no_jail (check): a linha [falta] do ai-jail, com o comando"
assert_contains "$(file_of "$TEST_TMP/fail_old_version_check/err")" "[atualizar] ai-jail 2.14.0  →  " "old_version (check): a linha [atualizar] do ai-jail, com o comando"
case_dir="$TEST_TMP/no_jail_control"
proj="$(new_project "$case_dir" JAIL_ENABLED='"true"')"
launch "$case_dir" "$proj" PATH="$min_with_jail_bin"
assert_eq "0" "$(file_of "$case_dir/rc")" "controle positivo: o mesmo PATH mínimo com o ai-jail falso: o launcher sai com 0$(file_of "$case_dir/err")"
assert_exists "$case_dir/claude.argv" "controle positivo: com o ai-jail falso, o claude falso é chamado"

echo
echo "== --jira-url (NS-53): só a configuração, sem jail nem regras do claude, e uma linha jira_url= =="
# shellcheck disable=SC2016 # o $(id) é literal de propósito.
for url_value in 'https://j/browse/' 'https://x  $(id) `id` \n %s b=c' ''; do
  case_dir="$TEST_TMP/jira_url_$(printf '%s' "$url_value" | md5sum | cut -c1-8)"
  proj="$(new_project "$case_dir" JAIL_ENABLED='"false"' "JIRA_URL=\"$url_value\"")"
  before="$(tree_snapshot "$proj")"
  run_agent "$case_dir" "$proj" -- --jira-url
  assert_eq "0|jira_url=$url_value" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "--jira-url com JIRA_URL=\"$url_value\": sai com 0 e imprime só jira_url= com o valor literal"
  assert_eq "1" "$(grep -c '' "$case_dir/out" 2> /dev/null || true)" "--jira-url com JIRA_URL=\"$url_value\": exatamente uma linha no stdout"
  assert_eq "" "$(file_of "$case_dir/err")" "--jira-url com JIRA_URL=\"$url_value\": nada no stderr"
  assert_eq "" "$(file_of "$case_dir/order")" "--jira-url com JIRA_URL=\"$url_value\": nem o ai-jail nem o claude"
  assert_eq "$before" "$(tree_snapshot "$proj")" "--jira-url com JIRA_URL=\"$url_value\": nenhum arquivo do projeto muda"
  assert_not_exists "$case_dir/logs" "--jira-url com JIRA_URL=\"$url_value\": nenhum log de prompt"
done
# A jail ligada e quebrada não importa: o --jira-url não roda o jail_check.
for broken in "sem ai-jail no PATH|PATH=$min_bin|" "ai-jail antigo|FAKE_JAIL_VERSION=2.14.0|" "JAIL_CLIPBOARD inválido||JAIL_CLIPBOARD=\"xyz\"" "host inválido||JAIL_ALLOW_HOSTS=\"https://x.io\""; do
  IFS='|' read -r broken_label broken_env broken_conf <<< "$broken"
  case_dir="$TEST_TMP/jira_url_jail_$(printf '%s' "$broken_label" | md5sum | cut -c1-8)"
  conf_args=(JAIL_ENABLED='"true"' JIRA_URL='"https://j/browse/"')
  [ -z "$broken_conf" ] || conf_args+=("$broken_conf")
  proj="$(new_project "$case_dir" "${conf_args[@]}")"
  env_args=()
  [ -z "$broken_env" ] || env_args+=("$broken_env")
  run_agent "$case_dir" "$proj" "${env_args[@]}" -- --jira-url
  assert_eq "0|jira_url=https://j/browse/" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "--jira-url com a jail ligada e quebrada ($broken_label): sai com 0 e dá o valor"
  assert_eq "" "$(file_of "$case_dir/order")" "--jira-url com a jail ligada e quebrada ($broken_label): o ai-jail não é chamado"
  # Controle positivo: o mesmo projeto e ambiente quebram o --check.
  run_agent "$case_dir" "$proj" "${env_args[@]}" -- --check
  assert_eq "1" "$(file_of "$case_dir/rc")" "controle positivo ($broken_label): o --check do mesmo projeto falha no jail_check"
done
case_dir="$TEST_TMP/jira_url_missing_key"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
grep -v '^JIRA_URL=' "$proj/.nick/nick.conf" > "$case_dir/conf" && mv "$case_dir/conf" "$proj/.nick/nick.conf"
run_agent "$case_dir" "$proj" -- --jira-url
assert_eq "0|jira_url=" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "--jira-url sem a chave: sai com 0 e jira_url= vazio"
assert_contains "$(file_of "$case_dir/err")" '  JIRA_URL=""' "--jira-url sem a chave: o aviso de chave ausente vai pro stderr"
case_dir="$TEST_TMP/jira_url_no_conf"
mkdir -p "$case_dir/proj"
run_agent "$case_dir" "$case_dir/proj" -- --jira-url
assert_eq "1|" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "--jira-url sem .nick/nick.conf: sai com 1, nada no stdout"
assert_eq "Erro: não há configuração do projeto em $case_dir/proj/.nick/nick.conf. Rode na raiz do projeto: $NICK_INIT" "$(file_of "$case_dir/err")" "--jira-url sem .nick/nick.conf: a mensagem de hoje"
assert_not_exists "$case_dir/proj/.nick" "--jira-url sem .nick/nick.conf: nada criado no projeto"
case_dir="$TEST_TMP/jira_url_legacy"
mkdir -p "$case_dir/proj"
config_lines > "$case_dir/proj/.nick.conf"
run_agent "$case_dir" "$case_dir/proj" -- --jira-url
assert_eq "1|" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "--jira-url só com o .nick.conf antigo: sai com 1, nada no stdout"
assert_contains "$(file_of "$case_dir/err")" "Erro: a configuração do projeto agora fica em .nick/nick.conf, e $case_dir/proj/.nick.conf não é mais lido." "--jira-url só com o .nick.conf antigo: a mensagem de migração"
case_dir="$TEST_TMP/jira_url_args"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"' JIRA_URL='"https://j/browse/"')"
for args in "--jira-url x" "--jira-url --check" "--jira-url --jira-url"; do
  # Lista de propósito: cada palavra é um argumento.
  # shellcheck disable=SC2086
  run_agent "$case_dir" "$proj" -- $args
  assert_eq "1|" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "argumentos '$args': sai com 1, nada no stdout"
  assert_eq "Erro: o --jira-url não aceita outros argumentos."$'\n'"$USAGE" "$(file_of "$case_dir/err")" "argumentos '$args': o erro e o uso no stderr"
done
assert_contains "$(sed -n '2,/^set -euo pipefail$/p' "$LAUNCHER")" "nick-agent --jira-url" "o comentário do topo do launcher cita o modo --jira-url"

echo
echo "== argumentos: qualquer outro uso sai com 1 e mostra o uso =="
case_dir="$TEST_TMP/args"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
arg_case=0
printf '%s' "$PROMPT_TEXT" > "$case_dir/prompt.md"
: > "$case_dir/vazio.md"
pf="$case_dir/prompt.md"
for args in "" "--foo" "--session-id $SESSION_ID" "--name x" "--session-id" "--session-id $SESSION_ID --name" "--check --name x" "--check --check" "--session-id $SESSION_ID --name x --check" "x" \
  "--session-id $SESSION_ID --name x" "--session-id $SESSION_ID --name x --type po" "--session-id $SESSION_ID --name x --prompt-file $pf" \
  "--session-id $SESSION_ID --name x --type xpto --prompt-file $pf" "--session-id $SESSION_ID --name x --type po --prompt-file $case_dir/nao-existe.md" \
  "--session-id $SESSION_ID --name x --type po --prompt-file $case_dir/vazio.md" "--session-id $SESSION_ID --name x --type po --prompt-file $case_dir" \
  "--session-id $SESSION_ID --name x --type po --prompt-file" \
  "--check --render po" "--render" "--session-id $SESSION_ID --render po"; do
  arg_case=$((arg_case + 1))
  rm -f "$case_dir/order"
  # Lista de propósito: cada palavra é um argumento.
  # shellcheck disable=SC2086
  run_agent "$case_dir" "$proj" -- $args
  assert_eq "1" "$(file_of "$case_dir/rc")" "argumentos '$args': sai com 1"
  assert_contains "$(file_of "$case_dir/err")" "Erro: " "argumentos '$args': Erro: no stderr"
  assert_contains "$(file_of "$case_dir/err")" "$USAGE" "argumentos '$args': o uso no stderr"
  assert_eq "" "$(file_of "$case_dir/order")" "argumentos '$args': nada é chamado"
done
for empty_case in "session" "name"; do
  rm -f "$case_dir/order"
  if [ "$empty_case" = "session" ]; then
    run_agent "$case_dir" "$proj" -- --session-id "" --name "$AGENT_NAME" --type po --prompt-file "$pf"
  else
    run_agent "$case_dir" "$proj" -- --session-id "$SESSION_ID" --name "" --type po --prompt-file "$pf"
  fi
  assert_eq "1" "$(file_of "$case_dir/rc")" "valor vazio ($empty_case): sai com 1"
  assert_contains "$(file_of "$case_dir/err")" "$USAGE" "valor vazio ($empty_case): o uso no stderr"
  assert_eq "" "$(file_of "$case_dir/order")" "valor vazio ($empty_case): nada é chamado"
done
assert_not_exists "$proj/.nick/.gitignore" "argumentos inválidos: nada criado no projeto"
rm -f "$case_dir/order"
run_agent "$case_dir" "$proj" -- --prompt-file "$pf" --type po --name "$AGENT_NAME" --session-id "$SESSION_ID"
assert_eq "0" "$(file_of "$case_dir/rc")" "controle positivo: os quatro em qualquer ordem também valem"
assert_not_exists "$case_dir/logs" "argumentos: nenhum log de prompt gravado"

echo
echo "== --render: monta o prompt pela ponte, grava o log fora do projeto e devolve log= + o status da jail =="
# render_args <type>: as respostas de exemplo de cada tipo, cada argumento terminado por NUL (use
# com mapfile -d ''; a descrição longa tem quebra de linha), já aparadas (é o que a casca manda,
# depois de aparar como o read).
render_args() {
  case "$1" in
    po) printf '%s\0' --title "Título de teste" --description "$EDITOR_DESCRIPTION" ;;
    po_discussion) printf '%s\0' --title "Assunto de teste" ;;
    po_jira) printf '%s\0' --jira-link "https://jira.example.com/browse/SC-1" --description "extra do jira" ;;
    po_sentry) printf '%s\0' --sentry-link "https://sentry.example.com/issues/1" ;;
    tech_leader) printf '%s\0' --jira-id SC-1 --title "Título da tarefa" --description "$EDITOR_DESCRIPTION" ;;
    tech_leader_jira) printf '%s\0' --jira-link "https://jira.example.com/browse/SC-2" --description "contexto extra" ;;
    development) printf '%s\0' --jira-id SC-1 ;;
    review) printf '%s\0' --jira-id SC-2 --plan-path outro/plano.md ;;
  esac
}
# render <case_dir> <cwd> <type> [VAR=valor...]: run_agent com --render <type> e as respostas de
# render_args.
render() {
  local case_dir="$1" cwd="$2" type="$3" args
  shift 3
  mapfile -t -d '' args < <(render_args "$type")
  run_agent "$case_dir" "$cwd" "$@" -- --render "$type" "${args[@]}"
}
render_conf=(JAIL_ENABLED='"false"' JIRA_ENABLED='"true"' SENTRY_ENABLED='"true"' PRODUCTION_ENABLED='"true"' PERMISSION_ENABLED='"true"' STACK_DESCRIPTION='"Bash"')
off_status="Jail (ai-jail): desligada — o agente roda direto no seu shell."
for type in "${ALL_TYPES[@]}"; do
  case_dir="$TEST_TMP/render_$type"
  proj="$(new_project "$case_dir" "${render_conf[@]}")"
  before="$(tree_snapshot "$proj")"
  render "$case_dir" "$proj" "$type"
  label="--render $type"
  assert_eq "0" "$(file_of "$case_dir/rc")" "$label: sai com 0$(file_of "$case_dir/err")"
  log="$(find "$case_dir/logs" -name "${type}_*.md" 2> /dev/null | head -n 1 || true)"
  assert_eq "1" "$(find "$case_dir/logs" -type f 2> /dev/null | wc -l || true)" "$label: um log só, no diretório de logs"
  assert_eq "true" "$([[ "$(basename "$log")" =~ ^${type}_[0-9]{8}_[0-9]{6}\.md$ ]] && echo true || echo false)" "$label: o log se chama <tipo>_<AAAAmmdd_HHMMSS>.md (o nome de sempre dos logs)"
  assert_eq "log=$log"$'\n'"$off_status" "$(file_of "$case_dir/out")" "$label: o stdout é log=<caminho absoluto> e o status da jail (jail_print_status)"
  assert_eq "/" "${log:0:1}" "$label: o caminho do log é absoluto"
  assert_eq "" "$(file_of "$case_dir/err")" "$label: nada no stderr"
  assert_contains "$(file_of "$log")" "## Troca de arquivos com o usuário" "$label: o log tem o exchange_block no fim"
  # shellcheck disable=SC2016
  assert_not_contains "$(file_of "$log")" '${' "$label: nenhuma variável sobra sem expandir"
  assert_eq "$before" "$(tree_snapshot "$proj")" "$label: nada muda no projeto (retrato recursivo)"
  assert_not_exists "$proj/.nick/.gitignore" "$label: sem .nick/.gitignore criado"
  assert_eq "" "$(file_of "$case_dir/order")" "$label: nem o ai-jail nem o claude"
done
assert_contains "$(file_of "$(find "$TEST_TMP/render_development/logs" -type f 2> /dev/null | head -n 1 || true)")" ".nick/docs/SC-1/plan.md" "--render development sem --plan-path: o plano padrão .nick/docs/<ID>/plan.md, calculado pelo bash"
review_log="$(file_of "$(find "$TEST_TMP/render_review/logs" -type f 2> /dev/null | head -n 1 || true)")"
assert_contains "$review_log" "outro/plano.md" "--render review com --plan-path: o caminho informado"
assert_contains "$review_log" ".nick/docs/SC-2/review.md" "--render review: o REVIEW_PATH ao lado do plano"
# O outro lado de cada um: development com --plan-path usa o caminho informado, e review sem ele
# usa o plano padrão (o REVIEW_PATH fica sempre em .nick/docs/<ID>/review.md).
case_dir="$TEST_TMP/render_plan_paths"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
run_agent "$case_dir" "$proj" -- --render development --jira-id SC-3 --plan-path meu/plano.md
plan_log="$(file_of "$(sed -n '1s/^log=//p' "$case_dir/out" 2> /dev/null || true)")"
assert_contains "$plan_log" "meu/plano.md" "--render development com --plan-path: o caminho informado"
assert_not_contains "$plan_log" ".nick/docs/SC-3/plan.md" "--render development com --plan-path: não o plano padrão"
rm -rf "$case_dir/logs"
run_agent "$case_dir" "$proj" -- --render review --jira-id SC-4
plan_log="$(file_of "$(sed -n '1s/^log=//p' "$case_dir/out" 2> /dev/null || true)")"
assert_contains "$plan_log" ".nick/docs/SC-4/plan.md" "--render review sem --plan-path: o plano padrão .nick/docs/<ID>/plan.md"
assert_contains "$plan_log" ".nick/docs/SC-4/review.md" "--render review sem --plan-path: o REVIEW_PATH ao lado do plano"
assert_contains "$(file_of "$(find "$TEST_TMP/render_po/logs" -type f 2> /dev/null | head -n 1 || true)")" "$EDITOR_DESCRIPTION" "--render po: a descrição longa vai inteira, com as quebras de linha"
# A jail ligada: o status é o de jail_print_status, depois do jail_check (com o Landlock dele).
case_dir="$TEST_TMP/render_jail_on"
proj="$(new_project "$case_dir" JAIL_ENABLED='"true"' JAIL_CLIPBOARD='"restrito"')"
render "$case_dir" "$proj" po_discussion
assert_eq "0" "$(file_of "$case_dir/rc")" "--render com a jail ligada: sai com 0"
assert_contains "$(sed -n 2p "$case_dir/out" 2> /dev/null || true)" "Jail (ai-jail): ativa" "--render com a jail ligada: a 2ª linha é o status da jail ligada"
assert_contains "$(sed -n 2p "$case_dir/out" 2> /dev/null || true)" "modo de clipboard restrito" "--render com a jail ligada: com o modo do JAIL_CLIPBOARD"
assert_eq "ai-jail -- true" "$(file_of "$case_dir/order")" "--render com a jail ligada: só a checagem -- true, nenhum lançamento"
assert_not_exists "$case_dir/claude.argv" "--render com a jail ligada: o claude não é chamado"

echo
echo "== --render: recusas (saída 1, uso no stderr, nenhum log) =="
case_dir="$TEST_TMP/render_refusals"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
refusal_case=0
# render_refused <message> <args...>: --render com <args>, recusado com <message> no stderr.
render_refused() {
  local message="$1"
  shift
  refusal_case=$((refusal_case + 1))
  rm -rf "$case_dir/logs" "$case_dir/order"
  run_agent "$case_dir" "$proj" -- --render "$@"
  local label="--render $*"
  assert_eq "1" "$(file_of "$case_dir/rc")" "$label: sai com 1"
  assert_contains "$(file_of "$case_dir/err")" "Erro: $message" "$label: Erro: $message"
  assert_contains "$(file_of "$case_dir/err")" "$USAGE" "$label: o uso no stderr"
  assert_eq "" "$(file_of "$case_dir/out")" "$label: nada no stdout"
  assert_not_exists "$case_dir/logs" "$label: nenhum log gravado"
  assert_eq "" "$(file_of "$case_dir/order")" "$label: nada é chamado"
}
render_refused "informe o tipo depois do --render."
render_refused "o tipo 'xpto' não existe." xpto --title a
render_refused "o tipo '../po' não existe." ../po --title a
render_refused "o tipo 'po_jira' não está disponível neste projeto." po_jira --jira-link x
render_refused "o tipo 'tech_leader_jira' não está disponível neste projeto." tech_leader_jira --jira-link x
render_refused "o tipo 'po_sentry' não está disponível neste projeto." po_sentry --sentry-link x
render_refused "a resposta --description não pertence ao tipo 'po_discussion'." po_discussion --title a --description b
render_refused "a resposta --plan-path não pertence ao tipo 'tech_leader'." tech_leader --jira-id SC-1 --title a --description b --plan-path x
render_refused "a resposta --title foi repetida." po_discussion --title a --title b
render_refused "falta a resposta --description do tipo 'po'." po --title a
render_refused "falta a resposta --title do tipo 'po'." po --title "" --description b
render_refused "falta a resposta --jira-id do tipo 'development'." development
render_refused "falta a resposta --jira-id do tipo 'review'." review --jira-id ""
# Só espaço, tab e \n: vazio para o read do menu de antes, numa resposta lida por ele (review do
# NS-35). A descrição longa vinha do editor, que aceita um texto só de espaços (o arquivo não é
# vazio): o controle positivo fica logo abaixo.
render_refused "falta a resposta --title do tipo 'po_discussion'." po_discussion --title "   "
render_refused "falta a resposta --jira-id do tipo 'development'." development --jira-id $'\t'
render_refused "falta a resposta --jira-link do tipo 'po_jira'." po_jira --jira-link " "
for bad_id in a/b .. "a b" "."; do
  render_refused "ID do Jira inválido: não pode ter /, .., espaço nem caractere de controle (ele vira o nome da pasta .nick/docs/<ID>/)." development --jira-id "$bad_id"
done
render_refused "falta o valor de --title." po_discussion --title
render_refused "argumento desconhecido: '--foo'" po_discussion --title a --foo b
render_refused "argumento desconhecido: 'x'" po_discussion x
case_dir="$TEST_TMP/render_blank_description"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
run_agent "$case_dir" "$proj" -- --render po --title a --description "   "
assert_eq "0" "$(file_of "$case_dir/rc")" "controle positivo: a descrição longa só com espaços é aceita, como no editor de antes"
# Os tipos com Jira/Sentry, com as flags ligadas: o controle positivo da recusa acima.
case_dir="$TEST_TMP/render_flags_on"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"' JIRA_ENABLED='"true"' SENTRY_ENABLED='"true"')"
run_agent "$case_dir" "$proj" -- --render po_jira --jira-link x
assert_eq "0" "$(file_of "$case_dir/rc")" "controle positivo: po_jira com JIRA_ENABLED=\"true\" sai com 0"
case_dir="$TEST_TMP/render_jira_typo"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"' JIRA_ENABLED='"TRUE"')"
run_agent "$case_dir" "$proj" -- --render po_jira --jira-link x
assert_eq "1" "$(file_of "$case_dir/rc")" "po_jira com JIRA_ENABLED=\"TRUE\" (não exato): recusado, a regra do type_available"

echo
echo "== --render: warn_legacy_plan no stderr para development e review =="
for type in development review; do
  case_dir="$TEST_TMP/render_legacy_$type"
  proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
  mkdir -p "$proj/docs/plans"
  : > "$proj/docs/plans/SC-1_x.md"
  run_agent "$case_dir" "$proj" -- --render "$type" --jira-id SC-1
  assert_eq "0" "$(file_of "$case_dir/rc")" "$type com docs/plans/SC-1_x.md: sai com 0"
  assert_eq "Aviso: .nick/docs/SC-1/plan.md não existe, mas há um plano no lugar antigo: docs/plans/SC-1_x.md — para usá-lo, informe esse caminho na pergunta abaixo." \
    "$(file_of "$case_dir/err")" "$type: o aviso do warn_legacy_plan no stderr"
  assert_contains "$(file_of "$case_dir/out")" "log=" "$type: o stdout continua log= e o status"
done

echo
echo "== --render sem o NICK_PROMPT_LOGS_DIR, ou com um caminho relativo (NS-75): sai com 1, sem log e sem pasta de logs padrão =="
logs_dir_message="Erro: o NICK_PROMPT_LOGS_DIR, a pasta dos logs do prompt, não foi informado ou não é um caminho absoluto. Quem roda o --render é o nick, que sempre informa essa variável."
logs_dir_case=0
for logs_dir_env in UNSET:NICK_PROMPT_LOGS_DIR NICK_PROMPT_LOGS_DIR= NICK_PROMPT_LOGS_DIR=logs NICK_PROMPT_LOGS_DIR=./logs; do
  logs_dir_case=$((logs_dir_case + 1))
  case_dir="$TEST_TMP/render_logs_dir_$logs_dir_case"
  proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
  before="$(tree_snapshot "$proj")"
  label="--render po_discussion com $logs_dir_env"
  run_agent "$case_dir" "$proj" "$logs_dir_env" -- --render po_discussion --title "Assunto de teste"
  assert_eq "1" "$(file_of "$case_dir/rc")" "$label: sai com 1"
  assert_eq "$logs_dir_message" "$(file_of "$case_dir/err")" "$label: a mensagem clara no stderr, exata"
  assert_eq "" "$(file_of "$case_dir/out")" "$label: nada no stdout (nem log=, nem o status da jail)"
  assert_eq "" "$(find "$case_dir" "$proj" -name 'po_discussion_*.md' 2> /dev/null || true)" "$label: nenhum log gravado"
  assert_eq "$before" "$(tree_snapshot "$proj")" "$label: nada muda no projeto (nem uma pasta logs/ relativa ao cwd)"
  assert_eq "" "$(file_of "$case_dir/order")" "$label: nem o ai-jail nem o claude"
done
assert_not_exists "$ROOT_DIR/auto_scrum/logs" "--render sem o NICK_PROMPT_LOGS_DIR: não existe a pasta auto_scrum/logs/ no repositório"
# Os outros modos não gravam log, então não precisam da variável.
case_dir="$TEST_TMP/logs_dir_other_modes"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"' JIRA_URL='"https://jira.example.com"')"
run_agent "$case_dir" "$proj" UNSET:NICK_PROMPT_LOGS_DIR -- --check
assert_eq "0|jail=false"$'\n'"jira=false"$'\n'"sentry=false"$'\n'"jira_url=https://jira.example.com" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "--check sem o NICK_PROMPT_LOGS_DIR: funciona"
run_agent "$case_dir" "$proj" UNSET:NICK_PROMPT_LOGS_DIR -- --jira-url
assert_eq "0" "$(file_of "$case_dir/rc")" "--jira-url sem o NICK_PROMPT_LOGS_DIR: sai com 0$(file_of "$case_dir/err")"
run_agent "$case_dir" "$proj" UNSET:NICK_PROMPT_LOGS_DIR -- --resume "$SESSION_ID" --name "$AGENT_NAME" --stage po --ticket-id NS-1
assert_eq "0" "$(file_of "$case_dir/rc")" "--resume sem o NICK_PROMPT_LOGS_DIR: sai com 0$(file_of "$case_dir/err")"
assert_contains "$(file_of "$case_dir/claude.argv")" "--resume" "--resume sem o NICK_PROMPT_LOGS_DIR: o claude é chamado com --resume"
# Controle positivo: com o caminho absoluto do caso, o mesmo --render grava o log.
case_dir="$TEST_TMP/render_logs_dir_ok"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
run_agent "$case_dir" "$proj" -- --render po_discussion --title "Assunto de teste"
assert_eq "0|1" "$(file_of "$case_dir/rc")|$(find "$case_dir/logs" -name 'po_discussion_*.md' 2> /dev/null | wc -l)" "controle positivo: com o NICK_PROMPT_LOGS_DIR absoluto, sai com 0 e grava um log"

echo
echo "== --jail-requirements (NS-75): os requisitos da jail desta máquina, byte a byte os capturados da antiga lib =="
# Os PATHs de cada caso partem do PATH mínimo (sem o ai-jail nem o bwrap reais da máquina): o
# bwrap falso é qualquer executável (os requisitos só o procuram no PATH).
req_bin="$TEST_TMP/req_bin"
cp -a "$min_with_jail_bin" "$req_bin"
# O caminho do executável (type -P): o command -v de um builtin, como o true, dá só o nome, e o
# link ficaria quebrado (bwrap -> true), um [falta] que o oráculo antigo, a própria lib no mesmo
# PATH, não via.
ln -s "$(type -P true)" "$req_bin/bwrap"
req_no_jail_bin="$TEST_TMP/req_no_jail_bin"
cp -a "$min_bin" "$req_no_jail_bin"
ln -s "$(type -P true)" "$req_no_jail_bin/bwrap"
# req_platform: o prefixo dos textos capturados (requirements/, NS-80) para o sistema real desta
# máquina (uname -s) e o seu /etc/os-release real, que é o que a ponte lê: no Linux, a família do
# ID/ID_LIKE na ordem da regra da jail (Arch, Debian/Ubuntu, Fedora/RHEL, outra) ou sem os-release;
# macOS; ou outro sistema. Os textos de cada família são iguais entre si (só o rótulo e os comandos
# mudam por família), então um capturado por família basta.
req_platform() {
  local ids=" "
  case "$(uname -s)" in
    Linux)
      if [ ! -f /etc/os-release ] || [ ! -r /etc/os-release ]; then
        echo linux-sem-os-release
        return 0
      fi
      ids+="$(sed -n 's/^\(ID\|ID_LIKE\)=//p' /etc/os-release | sed "s/^[\"']//; s/[\"']\$//" | tr '\n' ' ')"
      case "$ids " in
        *" arch "*) echo linux-arch ;;
        *" debian "* | *" ubuntu "*) echo linux-debian ;;
        *" fedora "* | *" rhel "*) echo linux-fedora ;;
        *) echo linux-outra ;;
      esac
      ;;
    Darwin) echo macos ;;
    *) echo outro ;;
  esac
}
# req_expected <ai-jail: ok|falta|antigo> <bwrap: ok|falta>: o texto capturado do cenário.
req_expected() {
  local platform
  platform="$(req_platform)"
  case "$platform" in
    linux-*) cat "$JAIL_FIXTURES/requirements/${platform}_ai-jail-$1_bwrap-$2.txt" ;;
    *) cat "$JAIL_FIXTURES/requirements/${platform}_ai-jail-$1.txt" ;;
  esac
}
# Num sistema que não é Linux nem macOS o capturado tem o nome do uname falso da captura
# (MINGW64_NT-10.0): a comparação byte a byte só vale no Linux e no macOS.
req_comparable=1
case "$(req_platform)" in
  outro) req_comparable=0 ;;
esac
req_case=0
for req in "tudo ok|$req_bin||[ok]    ai-jail 3.2.0|ok|ok" \
  "sem o ai-jail|$req_no_jail_bin||[falta] ai-jail|falta|ok" \
  "sem o bwrap|$min_with_jail_bin||[falta] bwrap (bubblewrap)|ok|falta" \
  "ai-jail fora da versão|$req_bin|FAKE_JAIL_VERSION=2.14.0|[atualizar] ai-jail 2.14.0|antigo|ok"; do
  IFS='|' read -r req_label req_path req_env req_marker req_jail req_bwrap <<< "$req"
  # Fora do Linux o bwrap não é requisito.
  [ "$(uname -s)" = "Linux" ] || [ "$req_label" != "sem o bwrap" ] || continue
  req_case=$((req_case + 1))
  case_dir="$TEST_TMP/jail_requirements_$req_case"
  mkdir -p "$case_dir/cwd"
  before="$(tree_snapshot "$case_dir/cwd")"
  req_env_args=(PATH="$req_path")
  [ -n "$req_env" ] && req_env_args+=("$req_env")
  run_agent "$case_dir" "$case_dir/cwd" "${req_env_args[@]}" -- --jail-requirements
  label="--jail-requirements ($req_label)"
  assert_eq "0" "$(file_of "$case_dir/rc")" "$label: sai com 0$(file_of "$case_dir/err")"
  if [ "$req_comparable" -eq 1 ]; then
    req_oracle="$(req_expected "$req_jail" "$req_bwrap"; printf '<FIM>')"
    assert_eq "$req_oracle" "$(cat "$case_dir/out" 2> /dev/null; printf '<FIM>')" "$label: o stdout é byte a byte o capturado da antiga lib ($(req_platform), ai-jail $req_jail, bwrap $req_bwrap)"
  fi
  assert_contains "$(file_of "$case_dir/out")" "Requisitos da jail" "$label: o cabeçalho dos requisitos"
  assert_contains "$(file_of "$case_dir/out")" "$req_marker" "$label: a linha $req_marker"
  assert_eq "" "$(file_of "$case_dir/err")" "$label: nada no stderr"
  assert_eq "" "$(file_of "$case_dir/order")" "$label: nem o jail_check (ai-jail -- true) nem o claude"
  assert_not_exists "$case_dir/claude.argv" "$label: o claude não é chamado"
  assert_eq "$before" "$(tree_snapshot "$case_dir/cwd")" "$label: nada é gravado no cwd (sem configuração, sem .nick/)"
  assert_not_exists "$case_dir/logs" "$label: nenhum log de prompt"
done
# Num projeto com a jail ligada e quebrada (ai-jail antigo), a configuração não é lida: sai com 0
# e só os requisitos, sem o aviso de chave ausente nem o erro do jail_check.
case_dir="$TEST_TMP/jail_requirements_project"
proj="$(new_project "$case_dir" JAIL_ENABLED='"true"')"
before="$(tree_snapshot "$proj")"
run_agent "$case_dir" "$proj" PATH="$req_bin" FAKE_JAIL_VERSION=2.14.0 -- --jail-requirements
assert_eq "0" "$(file_of "$case_dir/rc")" "--jail-requirements num projeto com a jail ligada e o ai-jail antigo: sai com 0"
assert_eq "" "$(file_of "$case_dir/err")" "--jail-requirements num projeto: nada no stderr (a configuração não é carregada)"
assert_eq "" "$(file_of "$case_dir/order")" "--jail-requirements num projeto: o jail_check não roda"
assert_eq "$before" "$(tree_snapshot "$proj")" "--jail-requirements num projeto: nada muda no projeto"
# Argumentos a mais: o erro de uso.
for req_extra in "x" "--check" "--jail-requirements"; do
  case_dir="$TEST_TMP/jail_requirements_extra_$req_extra"
  mkdir -p "$case_dir/cwd"
  run_agent "$case_dir" "$case_dir/cwd" -- --jail-requirements "$req_extra"
  assert_eq "1" "$(file_of "$case_dir/rc")" "--jail-requirements $req_extra: sai com 1"
  assert_eq "Erro: o --jail-requirements não aceita outros argumentos."$'\n'"$USAGE" "$(file_of "$case_dir/err")" "--jail-requirements $req_extra: o erro e o uso no stderr"
  assert_eq "" "$(file_of "$case_dir/out")" "--jail-requirements $req_extra: nada no stdout"
done
# Sem argumento nenhum: o erro lista todos os modos, o --jira-url e o --jail-requirements
# inclusive, e o uso.
case_dir="$TEST_TMP/no_args"
mkdir -p "$case_dir/cwd"
run_agent "$case_dir" "$case_dir/cwd" --
assert_eq "1" "$(file_of "$case_dir/rc")" "sem argumentos: sai com 1"
assert_eq "Erro: informe --check, --jira-url, --jail-requirements, --render <tipo>, --session-id <uuid> --name <nome> --type <tipo> --prompt-file <arquivo>, --resume <uuid> --name <nome> --stage <etapa> --ticket-id <id> (ou --epic-id <id>), --has-conversation <uuid> ou --link-check <uuid>."$'\n'"$USAGE" "$(file_of "$case_dir/err")" "sem argumentos: o erro lista todos os modos, e o uso"
assert_eq "" "$(file_of "$case_dir/out")" "sem argumentos: nada no stdout"
# O ramo do --jail-requirements no main não carrega configuração nem as regras do claude.
req_branch="$(sed -n '/^    --jail-requirements)$/,/^      ;;$/p' "$LAUNCHER")"
assert_contains "$req_branch" "__bridge jail requirements" "o ramo do --jail-requirements chama a ponte (nick __bridge jail requirements)"
assert_eq "" "$(grep -nE 'load_and_check|load_config|config_load|config_bridge_|__bridge claude|__bridge jail check' <<< "$req_branch" || true)" "o ramo do --jail-requirements não carrega configuração, não roda a checagem da jail nem lê as regras do claude"
assert_contains "$(sed -n '2,/^set -euo pipefail$/p' "$LAUNCHER")" "nick-agent --jail-requirements" "o cabeçalho do launcher documenta o --jail-requirements"

echo
echo "== lançamento: o prompt é o último argumento, e só o development tem --permission-mode auto =="
for type in "${ALL_TYPES[@]}"; do
  case_dir="$TEST_TMP/launch_$type"
  proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
  launch "$case_dir" "$proj" -- "$type"
  assert_eq "0" "$(file_of "$case_dir/rc")" "lançamento --type $type: sai com 0"
  assert_eq "$(expected_claude_argv "$case_dir" false "" "" "$type")" "$(file_of "$case_dir/claude.argv")" \
    "lançamento --type $type: claude --settings <regras>$([ "$type" = development ] && echo ' --permission-mode auto') --append-system-prompt <instrução> --session-id <uuid> --name <nome> <prompt>"
  if [ "$type" = "development" ]; then
    assert_contains "$(file_of "$case_dir/claude.argv")" "--permission-mode"$'\n'"auto" "lançamento --type development: --permission-mode auto"
  else
    assert_not_contains "$(file_of "$case_dir/claude.argv")" "--permission-mode" "lançamento --type $type: sem --permission-mode"
  fi
  assert_eq "$PROMPT_ARG" "$(tail -n 2 "$case_dir/claude.argv" 2> /dev/null || true)" "lançamento --type $type: o prompt é o último argumento"
done
assert_not_exists "$TEST_TMP/launch_po/logs" "lançamento: nenhum log de prompt (quem grava é o --render)"

echo
echo "== diferencial (NS-75, NS-78): os 8 tipos e a matriz de flags; o log é o prompt capturado do oráculo bash, e o argv do claude e as opções do ai-jail seguem o esqueleto literal de antes =="
# Até o NS-75, o oráculo destes casos era o antigo script de linha de comando do auto_scrum,
# rodado lado a lado; até o NS-78, o render_prompt do auto_scrum/prompt.sh, num bash à parte
# (bin/tests/fixtures/render_oracle.sh). Os dois saíram do repositório, e o gabarito virou:
# (1) para o log, o prompt capturado do oráculo bash antes de ele sair
# (NS-78, por um script de captura que saiu junto com o bash; ver .nick/docs/NS-78/), um arquivo
# por cenário e tipo em
# bin/tests/fixtures/prompts/test_nick_agent_<cenário>/<tipo>.md, com as respostas de render_args
# e a configuração do cenário, então o caminho do --render (o parse das respostas, o plano
# padrão, a configuração e a montagem) continua conferido byte a byte contra algo que não é o
# próprio Rust; (2) para o argv, o esqueleto literal que o script produzia, capturado antes da
# remoção (.nick/docs/NS-75/literais_capturados.txt), com marcadores para os valores longos:
# <regras> (o permissions.json), <aviso> (a instrução de não contornar uma recusa e, com a jail
# ligada, o aviso da jail, do texto capturado), <prompt> (o log) e <hosts padrão> (os --allow-host
# da lista padrão, lidos do nick/src/jail/allow_hosts.txt aqui).
# Os prompts capturados do nick/tests/stages.rs ficam na mesma pasta (stages_*), e os esqueletos
# do argv são os arquivos de bin/tests/fixtures/argv/ (o claude.txt e o claude_development.txt
# também lidos pelo nick/tests/stages.rs). Um template mudado de propósito muda esses arquivos:
# o teste write_prompt_fixtures (nick/tests/prompt_fixtures.rs, #[ignore]) os regrava
# (ABOUT.md, NS-78).
PROMPT_FIXTURES="$SCRIPT_DIR/fixtures/prompts"
ARGV_FIXTURES="$SCRIPT_DIR/fixtures/argv"
# options_until_dashes <file>: as linhas de <file> até o "--" (as opções do ai-jail).
options_until_dashes() {
  sed '/^--$/q' "$1" 2> /dev/null || true
}
# without_session <file>: o argv de <file> sem as 4 linhas --session-id <uuid> --name <nome>.
without_session() {
  awk -v id="$SESSION_ID" -v name="$AGENT_NAME" '
    skip > 0 { skip--; next }
    !done && $0 == "--session-id" { getline uuid; getline flag; getline value
      if (uuid == id && flag == "--name" && value == name) { done = 1; next }
      print; print uuid; print flag; print value; next }
    { print }' "$1" 2> /dev/null || true
}
# Os esqueletos literais (um argumento por linha), como o script de antes lançava.
skeleton_claude="$(cat "$ARGV_FIXTURES/claude.txt")"
skeleton_claude_dev="$(cat "$ARGV_FIXTURES/claude_development.txt")"
skeleton_jail="$(cat "$ARGV_FIXTURES/ai_jail_tudo_ligado.txt")"
assert_contains "$skeleton_claude"$'\n'"$skeleton_jail" "<prompt>" "guarda: os esqueletos de bin/tests/fixtures/argv/ foram lidos"
# <hosts padrão>: um --allow-host por host do nick/src/jail/allow_hosts.txt (sem comentário nem
# linha em branco), na ordem do arquivo.
default_hosts_args="$(default_hosts | awk '{ print "--allow-host"; print $1 }')"
assert_contains "$default_hosts_args" $'--allow-host\ndocs.claude.com' "guarda: a lista padrão de hosts foi lida (tem docs.claude.com)"
# expand_skeleton <skeleton> <case_dir> <jail> <hosts> <log>: troca os marcadores pelos valores.
expand_skeleton() {
  local text="$1" case_dir="$2" jail="$3" hosts="$4" log="$5" notice
  notice="$(permission_notice "$case_dir")"
  if [ "$jail" = "true" ]; then
    notice+=$'\n\n'"$(jail_notice_of "$hosts" "$ports_example")"
  fi
  text="${text/<regras>/"$(cat "$PERMISSIONS_JSON")"}"
  text="${text/<aviso>/"$notice"}"
  text="${text/<prompt>/"$(cat "$log")"}"
  text="${text/<hosts padrão>/"$default_hosts_args"}"
  printf '%s' "$text"
}
# A matriz (plano do NS-35, 4.2): nome|jail|chaves. Tudo desligado (TDD_ENABLED="false"), tudo
# ligado (com STACK_DESCRIPTION e JIRA_URL preenchidos e a jail ligada, que cobre cada papel com
# a jail ligada; os outros com a jail desligada) e cada flag ligada sozinha. A JIRA_URL (NS-53)
# não entra em template nenhum: o prompt não pode mudar por causa dela.
diff_matrix=(
  'tudo_desligado|false|TDD_ENABLED="false"'
  'tudo_ligado|true|JIRA_ENABLED="true";SENTRY_ENABLED="true";PRODUCTION_ENABLED="true";TDD_ENABLED="true";PERMISSION_ENABLED="true";STACK_DESCRIPTION="Bash e Rust";JIRA_URL="https://j/browse/"'
  'so_jira|false|JIRA_ENABLED="true";TDD_ENABLED="false"'
  'so_sentry|false|SENTRY_ENABLED="true";TDD_ENABLED="false"'
  'so_production|false|PRODUCTION_ENABLED="true";TDD_ENABLED="false"'
  'so_tdd|false|TDD_ENABLED="true"'
  'so_permission|false|PERMISSION_ENABLED="true";TDD_ENABLED="false"'
)
diff_types_seen=""
diff_cases=0
for diff_combo in "${diff_matrix[@]}"; do
  IFS='|' read -r diff_name diff_jail diff_keys <<< "$diff_combo"
  IFS=';' read -r -a diff_conf <<< "$diff_keys"
  diff_conf+=("JAIL_ENABLED=\"$diff_jail\"" JAIL_CLIPBOARD='"brando"' "JAIL_ALLOW_HOSTS=\"$hosts_example\"" "JAIL_FORWARD_PORTS=\"$ports_example\"")
  # Os tipos disponíveis com estas flags (po_jira/tech_leader_jira só com Jira, po_sentry só
  # com Sentry), na ordem de ALL_TYPES.
  diff_types=(po po_discussion)
  [[ " ${diff_conf[*]} " == *' JIRA_ENABLED="true" '* ]] && diff_types+=(po_jira)
  [[ " ${diff_conf[*]} " == *' SENTRY_ENABLED="true" '* ]] && diff_types+=(po_sentry)
  diff_types+=(tech_leader)
  [[ " ${diff_conf[*]} " == *' JIRA_ENABLED="true" '* ]] && diff_types+=(tech_leader_jira)
  diff_types+=(development review)
  diff_hosts="$(hosts_of "$TEST_TMP" "$([[ " ${diff_conf[*]} " == *' JIRA_ENABLED="true" '* ]] && echo true || echo false)" "$([[ " ${diff_conf[*]} " == *' SENTRY_ENABLED="true" '* ]] && echo true || echo false)" "$hosts_example")"
  for type in "${diff_types[@]}"; do
    diff_types_seen="$diff_types_seen $type"
    diff_cases=$((diff_cases + 1))
    ag_dir="$TEST_TMP/diff_${diff_name}_${type}"
    ag_proj="$(new_project "$ag_dir" "${diff_conf[@]}")"
    label="diferencial $diff_name, $type (jail $diff_jail)"
    render "$ag_dir" "$ag_proj" "$type"
    ag_log="$(sed -n '1s/^log=//p' "$ag_dir/out" 2> /dev/null || true)"
    captured="$PROMPT_FIXTURES/test_nick_agent_$diff_name/$type.md"
    assert_eq "0" "$(file_of "$ag_dir/rc")" "$label: o --render sai com 0$(file_of "$ag_dir/err")"
    assert_eq "true" "$([ -s "$captured" ] && cmp -s "$captured" "$ag_log" && echo true || echo false)" "$label: o log do --render é igual ao prompt capturado do oráculo bash, byte a byte"
    rm -f "$ag_dir/order"
    run_agent "$ag_dir" "$ag_proj" -- --session-id "$SESSION_ID" --name "$AGENT_NAME" --type "$type" --prompt-file "$ag_log"
    assert_eq "0" "$(file_of "$ag_dir/rc")" "$label: o lançamento sai com 0"
    diff_skeleton="$skeleton_claude"
    [ "$type" = "development" ] && diff_skeleton="$skeleton_claude_dev"
    assert_eq "$(expand_skeleton "$diff_skeleton" "$ag_dir" "$diff_jail" "$diff_hosts" "$ag_log")" "$(without_session "$ag_dir/claude.argv")" "$label: o argv do claude é o esqueleto de antes, tirando --session-id <uuid> --name <nome>"
    assert_eq "--session-id"$'\n'"$SESSION_ID"$'\n'"--name"$'\n'"$AGENT_NAME" "$(grep -A3 -x -- '--session-id' "$ag_dir/claude.argv" 2> /dev/null || true)" "$label: guarda: o launcher passa --session-id <uuid> --name <nome>"
    if [ "$diff_jail" = "true" ]; then
      assert_eq "$(expand_skeleton "$skeleton_jail" "$ag_dir" true "$diff_hosts" "$ag_log")" "$(options_until_dashes "$ag_dir/jail.argv")" "$label: o ai-jail recebe as opções do esqueleto de antes, até o --"
    else
      assert_not_exists "$ag_dir/jail.argv" "$label: o launcher não chama o ai-jail"
    fi
  done
done
for type in "${ALL_TYPES[@]}"; do
  assert_contains "$diff_types_seen " " $type " "diferencial: o tipo $type entrou na matriz"
done
assert_eq "41" "$diff_cases" "diferencial: os 41 casos de antes (os capturados em .nick/docs/NS-75/literais_capturados.txt)"
# Controles positivos: o without_session tira só as 4 linhas certas, e o expand_skeleton troca
# cada marcador (um esqueleto com um marcador que sobrou não passaria).
printf '%s\n' a --session-id "$SESSION_ID" --name "$AGENT_NAME" b > "$TEST_TMP/ws_sample"
assert_eq "a"$'\n'"b" "$(without_session "$TEST_TMP/ws_sample")" "controle positivo: without_session tira só --session-id <uuid> --name <nome>"
printf 'P\n\n' > "$TEST_TMP/skeleton_log"
skeleton_sample="$(expand_skeleton "$skeleton_jail"$'\n'"$skeleton_claude" "$TEST_TMP" true "x" "$TEST_TMP/skeleton_log")"
assert_not_contains "$skeleton_sample" "<" "controle positivo: expand_skeleton troca todos os marcadores"
assert_contains "$skeleton_sample" $'--append-system-prompt\n'"$(permission_notice "$TEST_TMP")" "controle positivo: o <aviso> começa com a instrução de não contornar uma recusa"
assert_contains "$skeleton_sample" $'\nP' "controle positivo: o <prompt> é o log, sem os \\n do fim (o \$(cat) do launcher)"


echo
echo "== --has-conversation: diz se o claude tem a conversa, sem configuração e sem gravar nada (NS-39) =="
# conv_file <config_dir> <dir>: o arquivo que o claude grava para a sessão SESSION_ID com o cwd
# em <dir>, calculado aqui por outro caminho (o sed com locale UTF-8, um caractere por vez): todo
# caractere fora de A-Z, a-z e 0-9 vira "-".
conv_file() {
  printf '%s/projects/%s/%s.jsonl' "$1" "$(printf '%s' "$2" | LC_ALL=C.UTF-8 sed 's/[^A-Za-z0-9]/-/g')" "$SESSION_ID"
}
# has_conv <case_dir> <cwd> [VAR=valor...]: run_agent com --has-conversation SESSION_ID.
has_conv() {
  local case_dir="$1" cwd="$2"
  shift 2
  run_agent "$case_dir" "$cwd" "$@" -- --has-conversation "$SESSION_ID"
}
# Um projeto sem .nick/nick.conf: o modo não depende da configuração.
case_dir="$TEST_TMP/conv_cfg"
proj="$case_dir/proj"
mkdir -p "$proj" "$case_dir/cfg"
before="$(tree_snapshot "$proj")"
has_conv "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/cfg"
assert_eq "0|conversation=false" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "sem o arquivo da conversa: conversation=false, saída 0"
assert_eq "" "$(file_of "$case_dir/err")" "sem o arquivo: nada no stderr"
expected_conv="$(conv_file "$case_dir/cfg" "$proj")"
mkdir -p "$(dirname "$expected_conv")"
: > "$expected_conv"
has_conv "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/cfg"
assert_eq "0|conversation=true"$'\n'"session=$SESSION_ID" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "com <CLAUDE_CONFIG_DIR>/projects/<cwd>/<uuid>.jsonl: conversation=true e session=<o próprio uuid> (sem cadeia)"
assert_eq "" "$(file_of "$case_dir/order")" "--has-conversation: nem o ai-jail nem o claude"
assert_eq "$before" "$(tree_snapshot "$proj")" "--has-conversation: nada muda no projeto (retrato recursivo)"
assert_not_exists "$proj/.nick" "--has-conversation: sem .nick/ criado"
# Outra sessão do mesmo projeto não conta.
run_agent "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/cfg" -- --has-conversation "1a2b3c4d-0000-4000-8000-000000000000"
assert_eq "conversation=false" "$(file_of "$case_dir/out")" "o arquivo de outra sessão não conta"
# Sem CLAUDE_CONFIG_DIR: o ~/.claude do HOME.
case_dir="$TEST_TMP/conv_home"
proj="$case_dir/proj"
mkdir -p "$proj"
home_conv="$(conv_file "$case_dir/home/.claude" "$proj")"
mkdir -p "$(dirname "$home_conv")"
: > "$home_conv"
has_conv "$case_dir" "$proj"
assert_eq "0|conversation=true"$'\n'"session=$SESSION_ID" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "sem CLAUDE_CONFIG_DIR: o \$HOME/.claude/projects/"
has_conv "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/outro"
assert_eq "conversation=false" "$(file_of "$case_dir/out")" "controle: com CLAUDE_CONFIG_DIR, o \$HOME/.claude não é olhado"
# Um cwd com _, ., espaço e acento: cada caractere vira um "-" (o é também, como o claude faz),
# mesmo com o locale C de quem chama (o launcher força UTF-8).
case_dir="$TEST_TMP/conv_chars"
proj="$case_dir/meu_proj.v2 com é"
mkdir -p "$proj" "$case_dir/cfg"
chars_conv="$(conv_file "$case_dir/cfg" "$proj")"
assert_contains "$chars_conv" "-meu-proj-v2-com--/" "guarda: o caminho esperado troca _, ., espaço e o é (um - só)"
mkdir -p "$(dirname "$chars_conv")"
: > "$chars_conv"
for locale_value in C.UTF-8 C POSIX; do
  has_conv "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/cfg" LC_ALL="$locale_value" LANG="$locale_value"
  assert_eq "0|conversation=true"$'\n'"session=$SESSION_ID" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "cwd com _, ., espaço e acento, LC_ALL=$locale_value: achada"
done
# O caminho físico (pwd -P), e não o do link.
case_dir="$TEST_TMP/conv_link"
mkdir -p "$case_dir/real/proj" "$case_dir/cfg"
ln -s "$case_dir/real" "$case_dir/link"
link_conv="$(conv_file "$case_dir/cfg" "$case_dir/real/proj")"
mkdir -p "$(dirname "$link_conv")"
: > "$link_conv"
has_conv "$case_dir" "$case_dir/link/proj" CLAUDE_CONFIG_DIR="$case_dir/cfg"
assert_eq "conversation=true"$'\n'"session=$SESSION_ID" "$(file_of "$case_dir/out")" "cwd por um link: vale o caminho físico (pwd -P)"
# A cadeia de continued-in (NS-50): o claude continuou a conversa noutra sessão, e o arquivo da
# antiga ganhou o registro, no formato real (claude 2.1.328). As sessões B e C, com o SESSION_ID
# como A.
CHAIN_B="0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a61"
CHAIN_C="0f8e4c2a-9b1d-4e6f-a3c5-7d9e1b2f4a62"
# continued_record <sessão> <próxima>: o registro que o claude grava ao trocar de sessão.
continued_record() {
  printf '{"type":"continued-in","timestamp":"2026-11-21T14:41:33.908Z","sessionId":"%s","continuedInSessionId":"%s"}\n' "$1" "$2"
}
# chain_files <config_dir> <dir>: grava a cadeia SESSION_ID → B → C na pasta do projeto <dir>,
# com conversa depois do registro no arquivo de A.
chain_files() {
  local folder
  folder="$(dirname "$(conv_file "$1" "$2")")"
  mkdir -p "$folder"
  { printf '{"type":"user","sessionId":"%s"}\n' "$SESSION_ID"; continued_record "$SESSION_ID" "$CHAIN_B"
    printf '{"type":"user","sessionId":"%s","message":"Deu certo"}\n' "$SESSION_ID"; } > "$folder/$SESSION_ID.jsonl"
  continued_record "$CHAIN_B" "$CHAIN_C" > "$folder/$CHAIN_B.jsonl"
  printf '{"type":"derived-from","sessions":[{"type":"claude_code_session","id":"%s","via":"fork"}]}\n' "$CHAIN_B" > "$folder/$CHAIN_C.jsonl"
}
case_dir="$TEST_TMP/conv_chain_cfg"
proj="$case_dir/proj"
mkdir -p "$proj"
chain_files "$case_dir/cfg" "$proj"
before="$(tree_snapshot "$proj")"
cfg_before="$(tree_snapshot "$case_dir/cfg")"
has_conv "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/cfg"
assert_eq "0|conversation=true"$'\n'"session=$CHAIN_C" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "cadeia de dois saltos via CLAUDE_CONFIG_DIR: session=<C>"
assert_eq "" "$(file_of "$case_dir/err")" "cadeia: nada no stderr"
assert_eq "" "$(file_of "$case_dir/order")" "cadeia: nem o ai-jail nem o claude"
assert_eq "$before" "$(tree_snapshot "$proj")" "cadeia: nada muda no projeto (retrato recursivo)"
assert_eq "$cfg_before" "$(tree_snapshot "$case_dir/cfg")" "cadeia: nada muda na pasta do claude (retrato recursivo)"
case_dir="$TEST_TMP/conv_chain_home"
proj="$case_dir/proj"
mkdir -p "$proj"
chain_files "$case_dir/home/.claude" "$proj"
has_conv "$case_dir" "$proj"
assert_eq "0|conversation=true"$'\n'"session=$CHAIN_C" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "cadeia de dois saltos via \$HOME/.claude: session=<C>"
# A sessão seguinte sem arquivo: a resposta é a última que existe.
rm -f "$(dirname "$(conv_file "$case_dir/home/.claude" "$proj")")/$CHAIN_C.jsonl"
has_conv "$case_dir" "$proj"
assert_eq "0|conversation=true"$'\n'"session=$CHAIN_B" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "o salto para um arquivo que não existe: para antes dele (B)"
# O arquivo inicial ilegível: a conversa existe, e a retomada usa a sessão guardada.
if [ "$(id -u)" -eq 0 ]; then
  echo "  PULADO: arquivo inicial ilegível (rodando como root, que lê mesmo com chmod 000)"
else
  case_dir="$TEST_TMP/conv_chain_unreadable"
  proj="$case_dir/proj"
  mkdir -p "$proj"
  chain_files "$case_dir/cfg" "$proj"
  chmod 000 "$(conv_file "$case_dir/cfg" "$proj")"
  has_conv "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/cfg"
  chmod 600 "$(conv_file "$case_dir/cfg" "$proj")"
  assert_eq "0|conversation=true"$'\n'"session=$SESSION_ID" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "arquivo inicial ilegível: conversation=true e session=<o próprio>"
  assert_eq "" "$(file_of "$case_dir/err")" "arquivo inicial ilegível: nada no stderr"
fi
# Sem o arquivo, a resposta continua uma linha só, mesmo com os arquivos da cadeia na pasta.
case_dir="$TEST_TMP/conv_chain_lost"
proj="$case_dir/proj"
mkdir -p "$proj"
chain_files "$case_dir/cfg" "$proj"
rm -f "$(conv_file "$case_dir/cfg" "$proj")"
has_conv "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/cfg"
assert_eq "0|conversation=false" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "sem o arquivo da sessão: conversation=false, uma linha só (mesmo com B e C na pasta)"
# Argumentos inválidos.
case_dir="$TEST_TMP/conv_args"
mkdir -p "$case_dir/proj"
for args in "--has-conversation" "--has-conversation $SESSION_ID x" "--has-conversation $SESSION_ID --check"; do
  # Lista de propósito: cada palavra é um argumento.
  # shellcheck disable=SC2086
  run_agent "$case_dir" "$case_dir/proj" -- $args
  assert_eq "1" "$(file_of "$case_dir/rc")" "argumentos '$args': sai com 1"
  assert_contains "$(file_of "$case_dir/err")" "$USAGE" "argumentos '$args': o uso no stderr"
  assert_eq "" "$(file_of "$case_dir/out")" "argumentos '$args': nada no stdout"
done
run_agent "$case_dir" "$case_dir/proj" -- --has-conversation ""
assert_eq "1" "$(file_of "$case_dir/rc")" "--has-conversation com UUID vazio: sai com 1"

echo
echo "== --link-check: a conversa colada é deste projeto? (NS-62), sem configuração e sem gravar nada =="
# link_record <cwd>: um registro de mensagem no formato real (D5 do plano do NS-62), com o conteúdo
# antes do cwd; <cwd> vai como está no texto do JSON.
link_record() {
  printf '{"parentUuid":null,"isSidechain":false,"type":"user","message":{"role":"user","content":"oi"},"uuid":"u-1","userType":"external","cwd":"%s","sessionId":"%s","version":"2.1.328"}\n' "$1" "$SESSION_ID"
}
# link_conversation <config_dir> <pasta do projeto> <cwd gravado> [sessão]: grava a conversa
# [sessão] (padrão: SESSION_ID) na pasta do claude de <pasta do projeto>, com as linhas sem cwd do
# começo de um arquivo real e o registro com <cwd gravado>; imprime o caminho do arquivo.
link_conversation() {
  local file session="${4:-$SESSION_ID}"
  file="$(dirname "$(conv_file "$1" "$2")")/$session.jsonl"
  mkdir -p "$(dirname "$file")"
  { printf '{"type":"custom-title","customTitle":"x","sessionId":"%s"}\n' "$session"
    printf '{"type":"mode","mode":"normal","sessionId":"%s"}\n' "$session"
    link_record "$3"; } > "$file"
  printf '%s' "$file"
}
# link_check <case_dir> <cwd> [VAR=valor...]: run_agent com --link-check SESSION_ID.
link_check() {
  local case_dir="$1" cwd="$2"
  shift 2
  run_agent "$case_dir" "$cwd" "$@" -- --link-check "$SESSION_ID"
}
# link_age_of <case_dir>: o número da linha age= da resposta (vazio sem ela).
link_age_of() {
  sed -n 's/^age=\([0-9][0-9]*\)$/\1/p' "$1/out"
}
# link_ok <case_dir> <sessão> <descrição>: saída 0, as três linhas do ok (com a sessão e um age
# numérico), nada no stderr e nada lançado.
link_ok() {
  assert_eq "0|link=ok"$'\n'"session=$2"$'\n'"age=$(link_age_of "$1")" "$(file_of "$1/rc")|$(file_of "$1/out")" "$3: link=ok, session=<$2> e age=<segundos>"
  [ -n "$(link_age_of "$1")" ] || { echo "  FAIL: $3: sem age numérico"; failures=$((failures + 1)); }
  assert_eq "" "$(file_of "$1/err")" "$3: nada no stderr"
  assert_eq "" "$(file_of "$1/order")" "$3: nem o ai-jail nem o claude"
}
# Um projeto sem .nick/nick.conf: o modo não depende da configuração.
case_dir="$TEST_TMP/link_cfg"
proj="$case_dir/proj"
mkdir -p "$proj"
link_file="$(link_conversation "$case_dir/cfg" "$proj" "$proj")"
before="$(tree_snapshot "$proj")"
cfg_before="$(tree_snapshot "$case_dir/cfg")"
link_check "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/cfg"
link_ok "$case_dir" "$SESSION_ID" "a conversa do projeto via CLAUDE_CONFIG_DIR, sem .nick/nick.conf"
if [ -n "$(link_age_of "$case_dir")" ] && [ "$(link_age_of "$case_dir")" -lt 60 ]; then
  echo "  OK: arquivo recém-gravado: age pequeno ($(link_age_of "$case_dir") s)"
else
  echo "  FAIL: arquivo recém-gravado: age pequeno (obtido: '$(link_age_of "$case_dir")')"
  failures=$((failures + 1))
fi
assert_eq "$before" "$(tree_snapshot "$proj")" "--link-check: nada muda no projeto (retrato recursivo)"
assert_eq "$cfg_before" "$(tree_snapshot "$case_dir/cfg")" "--link-check: nada muda na pasta do claude (retrato recursivo)"
assert_not_exists "$proj/.nick" "--link-check: sem .nick/ criado"
# A idade antiga: 10 minutos.
touch -d '10 minutes ago' "$link_file"
link_check "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/cfg"
link_ok "$case_dir" "$SESSION_ID" "arquivo de 10 minutos atrás"
if [ -n "$(link_age_of "$case_dir")" ] && [ "$(link_age_of "$case_dir")" -ge 600 ] && [ "$(link_age_of "$case_dir")" -lt 700 ]; then
  echo "  OK: arquivo de 10 minutos atrás: age >= 600 ($(link_age_of "$case_dir") s)"
else
  echo "  FAIL: arquivo de 10 minutos atrás: age >= 600 (obtido: '$(link_age_of "$case_dir")')"
  failures=$((failures + 1))
fi
# Um arquivo do futuro (relógio adiantado): age 0, nunca negativo.
touch -d '10 minutes' "$link_file"
link_check "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/cfg"
assert_eq "0|age=0" "$(file_of "$case_dir/rc")|$(sed -n 3p "$case_dir/out")" "arquivo com mtime no futuro: age=0 (negativo vira 0)"
# Outra sessão do mesmo projeto não conta.
run_agent "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/cfg" -- --link-check "1a2b3c4d-0000-4000-8000-000000000000"
assert_eq "0|link=missing" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "o arquivo de outra sessão não conta: link=missing"
# Sem CLAUDE_CONFIG_DIR: o ~/.claude do HOME.
case_dir="$TEST_TMP/link_home"
proj="$case_dir/proj"
mkdir -p "$proj"
link_conversation "$case_dir/home/.claude" "$proj" "$proj" > /dev/null
link_check "$case_dir" "$proj"
link_ok "$case_dir" "$SESSION_ID" "sem CLAUDE_CONFIG_DIR: o \$HOME/.claude/projects/"
link_check "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/outro"
assert_eq "0|link=missing" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "controle: com CLAUDE_CONFIG_DIR, o \$HOME/.claude não é olhado (link=missing)"
assert_eq "" "$(file_of "$case_dir/err")" "link=missing: nada no stderr"
# A colisão de pasta (D6): /x/meu_app e /x/meu-app caem na mesma pasta do claude (-x-meu-app).
case_dir="$TEST_TMP/link_collision"
mkdir -p "$case_dir/x/meu-app" "$case_dir/x/meu_app"
assert_eq "$(dirname "$(conv_file /c "$case_dir/x/meu-app")")" "$(dirname "$(conv_file /c "$case_dir/x/meu_app")")" "guarda: meu-app e meu_app têm a mesma pasta no claude"
link_conversation "$case_dir/cfg" "$case_dir/x/meu_app" "$case_dir/x/meu_app" > /dev/null
link_check "$case_dir" "$case_dir/x/meu-app" CLAUDE_CONFIG_DIR="$case_dir/cfg"
assert_eq "0|link=other-cwd"$'\n'"cwd=$case_dir/x/meu_app" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "a conversa de meu_app, achada na pasta de meu-app: link=other-cwd com o cwd de lá"
assert_eq "" "$(file_of "$case_dir/err")" "link=other-cwd: nada no stderr"
link_check "$case_dir" "$case_dir/x/meu_app" CLAUDE_CONFIG_DIR="$case_dir/cfg"
link_ok "$case_dir" "$SESSION_ID" "controle: no próprio meu_app, a mesma conversa"
# O mesmo nome de pasta, com outro pai: /a/proj e /b/proj têm pastas diferentes no claude.
case_dir="$TEST_TMP/link_parent"
mkdir -p "$case_dir/a/proj" "$case_dir/b/proj"
link_conversation "$case_dir/cfg" "$case_dir/b/proj" "$case_dir/b/proj" > /dev/null
link_check "$case_dir" "$case_dir/a/proj" CLAUDE_CONFIG_DIR="$case_dir/cfg"
assert_eq "0|link=missing" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "a conversa de /b/proj, colada em /a/proj: link=missing"
# Sem cwd, ou com escape no cwd: unknown-cwd.
case_dir="$TEST_TMP/link_unknown"
proj="$case_dir/proj"
mkdir -p "$proj"
link_file="$(link_conversation "$case_dir/cfg" "$proj" "$proj")"
printf '{"type":"custom-title","customTitle":"x","sessionId":"%s"}\n' "$SESSION_ID" > "$link_file"
link_check "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/cfg"
assert_eq "0|link=unknown-cwd" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "conversa sem cwd: link=unknown-cwd"
link_record "${proj}\\u00e9" > "$link_file"
link_check "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/cfg"
assert_eq "0|link=unknown-cwd" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "cwd com escape do JSON: link=unknown-cwd (não é decodificado)"
assert_eq "" "$(file_of "$case_dir/err")" "link=unknown-cwd: nada no stderr"
# O projeto por um link simbólico: o claude grava o caminho físico, e o pwd -P também é físico.
case_dir="$TEST_TMP/link_symlink"
mkdir -p "$case_dir/real/proj"
ln -s "$case_dir/real" "$case_dir/link"
link_conversation "$case_dir/cfg" "$case_dir/real/proj" "$case_dir/real/proj" > /dev/null
link_check "$case_dir" "$case_dir/link/proj" CLAUDE_CONFIG_DIR="$case_dir/cfg"
link_ok "$case_dir" "$SESSION_ID" "cwd por um link (lógico ≠ físico), cwd gravado físico"
# Acento e espaço no caminho, nos três locales (o launcher força UTF-8).
case_dir="$TEST_TMP/link_chars"
proj="$case_dir/meu proj ação"
mkdir -p "$proj"
link_conversation "$case_dir/cfg" "$proj" "$proj" > /dev/null
for locale_value in C POSIX C.UTF-8; do
  link_check "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/cfg" LC_ALL="$locale_value" LANG="$locale_value"
  link_ok "$case_dir" "$SESSION_ID" "acento e espaço no caminho, LC_ALL=$locale_value"
done
# A cadeia (NS-50, D7): session=<C>, e o age é o do arquivo de C, a sessão que vai ser retomada.
case_dir="$TEST_TMP/link_chain"
proj="$case_dir/proj"
mkdir -p "$proj"
chain_files "$case_dir/cfg" "$proj"
link_folder="$(dirname "$(conv_file "$case_dir/cfg" "$proj")")"
link_record "$proj" >> "$link_folder/$SESSION_ID.jsonl"
touch -d '1 hour ago' "$link_folder/$SESSION_ID.jsonl" "$link_folder/$CHAIN_B.jsonl"
link_check "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/cfg"
link_ok "$case_dir" "$CHAIN_C" "cadeia de dois saltos: session=<C>"
if [ -n "$(link_age_of "$case_dir")" ] && [ "$(link_age_of "$case_dir")" -lt 60 ]; then
  echo "  OK: cadeia: o age é o do arquivo de C, recente ($(link_age_of "$case_dir") s), e não o de A (1 hora)"
else
  echo "  FAIL: cadeia: o age é o do arquivo de C (obtido: '$(link_age_of "$case_dir")')"
  failures=$((failures + 1))
fi
touch -d '10 minutes ago' "$link_folder/$CHAIN_C.jsonl"
touch "$link_folder/$SESSION_ID.jsonl"
link_check "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/cfg"
if [ -n "$(link_age_of "$case_dir")" ] && [ "$(link_age_of "$case_dir")" -ge 600 ]; then
  echo "  OK: controle: C de 10 minutos e A de agora dão o age de C ($(link_age_of "$case_dir") s)"
else
  echo "  FAIL: controle: C de 10 minutos e A de agora dão o age de C (obtido: '$(link_age_of "$case_dir")')"
  failures=$((failures + 1))
fi
# O cwd é conferido no arquivo do ID colado: com o cwd de outro projeto em A, a cadeia não salva.
link_record "/outro" > "$link_folder/$SESSION_ID.jsonl"
continued_record "$SESSION_ID" "$CHAIN_B" >> "$link_folder/$SESSION_ID.jsonl"
link_record "$proj" >> "$link_folder/$CHAIN_C.jsonl"
link_check "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/cfg"
assert_eq "0|link=other-cwd"$'\n'"cwd=/outro" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "o cwd vale o do arquivo do ID colado, não o da sessão final"
# A data do arquivo que não dá para ler: mensagem no stderr e saída 1 (um stat falso que falha).
case_dir="$TEST_TMP/link_stat"
proj="$case_dir/proj"
mkdir -p "$proj" "$case_dir/fakebin"
link_conversation "$case_dir/cfg" "$proj" "$proj" > /dev/null
printf '#!/usr/bin/env bash\nexit 1\n' > "$case_dir/fakebin/stat"
chmod +x "$case_dir/fakebin/stat"
link_check "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/cfg" PATH="$case_dir/fakebin:$FIXTURES_BIN:$PATH"
assert_eq "1|" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "stat que falha: saída 1 e nada no stdout"
assert_contains "$(file_of "$case_dir/err")" "Erro: não consegui ler a data da conversa" "stat que falha: a mensagem no stderr"
printf '#!/usr/bin/env bash\necho abc\n' > "$case_dir/fakebin/stat"
link_check "$case_dir" "$proj" CLAUDE_CONFIG_DIR="$case_dir/cfg" PATH="$case_dir/fakebin:$FIXTURES_BIN:$PATH"
assert_eq "1|" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "stat que responde algo que não é número: saída 1 e nada no stdout"
# Argumentos: ausente, vazio, a mais, maiúsculo, ../x, curto e com quebra de linha.
case_dir="$TEST_TMP/link_args"
mkdir -p "$case_dir/proj"
link_upper="$(printf '%s' "$SESSION_ID" | tr 'a-f' 'A-F')"
for args in "--link-check" "--link-check $SESSION_ID x" "--link-check $SESSION_ID --check" "--link-check $link_upper" \
  "--link-check ../x" "--link-check ${SESSION_ID%?}" "--link-check ${SESSION_ID}0"; do
  # Lista de propósito: cada palavra é um argumento.
  # shellcheck disable=SC2086
  run_agent "$case_dir" "$case_dir/proj" -- $args
  assert_eq "1" "$(file_of "$case_dir/rc")" "argumentos '$args': sai com 1"
  assert_contains "$(file_of "$case_dir/err")" "$USAGE" "argumentos '$args': o uso no stderr"
  assert_eq "" "$(file_of "$case_dir/out")" "argumentos '$args': nada no stdout"
done
for link_bad in "" "$SESSION_ID"$'\n'"$SESSION_ID" "x"$'\n'"$SESSION_ID"; do
  run_agent "$case_dir" "$case_dir/proj" -- --link-check "$link_bad"
  assert_eq "1|" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "--link-check com '${link_bad//$'\n'/\\n}': sai com 1 e nada no stdout"
done
assert_contains "$USAGE" "| --link-check <uuid>" "guarda: o uso desta suíte cita o --link-check"

echo
echo "== --resume: reabre a conversa pelo mesmo caminho do lançamento, sem prompt (NS-39) =="
# O aviso do ID novo, escrito aqui à mão (o texto é do binário, nick/src/prompt.rs, NS-78; antes,
# do auto_scrum/prompt.sh).
id_notice() {
  printf 'O ID deste ticket mudou de %s para %s depois que esta conversa começou. A pasta do ticket agora é .nick/docs/%s/ (antes era .nick/docs/%s/): use o caminho novo para o plano, o review e os artefatos.' "$1" "$2" "$2" "$1"
}
# expected_resume_argv <case_dir> <jail> <hosts> <ports> <stage> <notice do ID>: o argv do claude
# na retomada: as regras, --permission-mode auto só com development, um --append-system-prompt
# sempre (a instrução de permissão, NS-41, e depois o aviso da jail e/ou o do ID, cada um depois de
# uma linha em branco) e --resume/--name por último.
expected_resume_argv() {
  local case_dir="$1" jail="$2" hosts="$3" ports="$4" stage="$5" id_text="$6" notice args=()
  args=(--settings "$(cat "$PERMISSIONS_JSON")")
  [ "$stage" = "development" ] && args+=(--permission-mode auto)
  notice="$(permission_notice "$case_dir")"
  if [ "$jail" = "true" ]; then
    notice+=$'\n\n'"$(jail_notice_of "$hosts" "$ports")"
  fi
  if [ -n "$id_text" ]; then
    notice+=$'\n\n'"$id_text"
  fi
  args+=(--append-system-prompt "$notice")
  args+=(--resume "$SESSION_ID" --name "$AGENT_NAME")
  printf '%s\n' "${args[@]}"
}
# resume <case_dir> <cwd> <stage> <opened> <ticket> [VAR=valor...] [-- args...]: run_agent com
# --resume (sem --opened-id quando <opened> é vazio); os [args] depois do -- vão no fim do argv do
# launcher (NS-57: ex: --no-jail).
resume() {
  local case_dir="$1" cwd="$2" stage="$3" opened="$4" ticket="$5" args env_args=()
  shift 5
  while [ "$#" -gt 0 ] && [ "$1" != "--" ]; do
    env_args+=("$1")
    shift
  done
  [ "$#" -gt 0 ] && shift
  args=(--resume "$SESSION_ID" --name "$AGENT_NAME" --stage "$stage")
  [ -n "$opened" ] && args+=(--opened-id "$opened")
  args+=(--ticket-id "$ticket" "$@")
  run_agent "$case_dir" "$cwd" "${env_args[@]}" -- "${args[@]}"
}
# Jail ligada, o mesmo ID: o argv do ai-jail é o do lançamento, e o claude recebe só o aviso da
# jail.
case_dir="$TEST_TMP/resume_jail_on"
proj="$(new_project "$case_dir" "${jail_on_conf[@]}")"
resume "$case_dir" "$proj" po NS-1 NS-1
hosts="$(hosts_of "$case_dir" true true "$hosts_example")"
assert_eq "0" "$(file_of "$case_dir/rc")" "retomada com a jail ligada: sai com 0$(file_of "$case_dir/err")"
assert_eq "$(expected_resume_argv "$case_dir" true "$hosts" "$ports_example" po "")" "$(file_of "$case_dir/claude.argv")" \
  "jail ligada, mesmo ID: claude --settings <regras> --append-system-prompt <instrução + aviso da jail> --resume <uuid> --name <nome>"
assert_eq "ai-jail -- true"$'\n'"ai-jail"$'\n'"claude" "$(file_of "$case_dir/order")" "jail ligada: a checagem, depois o lançamento pelo ai-jail"
assert_contains "$(file_of "$case_dir/out")" "Jail (ai-jail): ativa" "jail ligada: o jail_print_status no terminal"
assert_eq "PWD=$proj" "$(env_pwd "$case_dir")" "a retomada roda com o cwd no projeto"
assert_eq "--name"$'\n'"$AGENT_NAME" "$(tail -n 2 "$case_dir/claude.argv" 2> /dev/null || true)" "sem prompt posicional: o último argumento é o nome"
assert_contains "$(file_of "$case_dir/claude.argv")" '"disableAgentView": true' "a retomada: o --settings leva \"disableAgentView\": true (NS-50)"
assert_exists "$proj/.nick/.gitignore" "a retomada roda o config_dir_prepare, como o lançamento"
# Diferencial: as opções do ai-jail até o -- são as do lançamento normal com a mesma configuração.
diff_launch="$TEST_TMP/resume_jail_on_launch"
mkdir -p "$diff_launch"
cp -a "$proj" "$diff_launch/proj"
launch "$diff_launch" "$diff_launch/proj" HOME="$case_dir/home"
assert_contains "$(options_until_dashes "$diff_launch/jail.argv")" "--forward-port" "guarda: o lançamento chamou o ai-jail com as opções"
assert_eq "$(options_until_dashes "$diff_launch/jail.argv")" "$(options_until_dashes "$case_dir/jail.argv")" \
  "diferencial: a retomada chama o ai-jail com as mesmas opções do lançamento até o --"
# Jail ligada, o ID mudou: os dois avisos num --append-system-prompt só.
case_dir="$TEST_TMP/resume_jail_on_id"
proj="$(new_project "$case_dir" "${jail_on_conf[@]}")"
resume "$case_dir" "$proj" review NS-1 NS-9
hosts="$(hosts_of "$case_dir" true true "$hosts_example")"
assert_eq "$(expected_resume_argv "$case_dir" true "$hosts" "$ports_example" review "$(id_notice NS-1 NS-9)")" "$(file_of "$case_dir/claude.argv")" \
  "jail ligada, ID mudou: a instrução, o aviso da jail e o aviso do ID, separados por uma linha em branco, num --append-system-prompt só"
assert_eq "1" "$(grep -cx -- '--append-system-prompt' "$case_dir/claude.argv" || true)" "um único --append-system-prompt"
assert_contains "$(file_of "$case_dir/claude.argv")" ".nick/docs/NS-9/" "o aviso cita a pasta nova"
# Jail desligada: só o aviso do ID, ou nenhum.
case_dir="$TEST_TMP/resume_jail_off_id"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
resume "$case_dir" "$proj" tech_leader 3f9a0c7e SC-7
assert_eq "0" "$(file_of "$case_dir/rc")" "jail desligada: sai com 0"
assert_eq "$(expected_resume_argv "$case_dir" false "" "" tech_leader "$(id_notice 3f9a0c7e SC-7)")" "$(file_of "$case_dir/claude.argv")" \
  "jail desligada, ID mudou: a instrução e o aviso do ID"
assert_not_exists "$case_dir/jail.argv" "jail desligada: o ai-jail não é chamado"
assert_contains "$(file_of "$case_dir/out")" "Jail (ai-jail): desligada" "jail desligada: o jail_print_status"
for same_case in "NS-1|NS-1" "|NS-1"; do
  IFS='|' read -r same_opened same_ticket <<< "$same_case"
  case_dir="$TEST_TMP/resume_jail_off_same_${same_opened:-sem}"
  proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
  resume "$case_dir" "$proj" po "$same_opened" "$same_ticket"
  assert_eq "$(expected_resume_argv "$case_dir" false "" "" po "")" "$(file_of "$case_dir/claude.argv")" \
    "jail desligada, --opened-id '${same_opened}' e --ticket-id $same_ticket: um --append-system-prompt só com a instrução"
  assert_eq "1" "$(grep -cx -- '--append-system-prompt' "$case_dir/claude.argv" || true)" "mesmo ID: um único --append-system-prompt (opened '${same_opened}')"
  assert_not_contains "$(file_of "$case_dir/claude.argv")" ".nick/docs/" "mesmo ID: sem o aviso do ID (opened '${same_opened}')"
done
# A etapa decide o modo auto: só development.
for stage in po tech_leader development review; do
  case_dir="$TEST_TMP/resume_stage_$stage"
  proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
  resume "$case_dir" "$proj" "$stage" NS-1 NS-1
  assert_eq "$(expected_resume_argv "$case_dir" false "" "" "$stage" "")" "$(file_of "$case_dir/claude.argv")" "--stage $stage: o argv da retomada"
  if [ "$stage" = "development" ]; then
    assert_contains "$(file_of "$case_dir/claude.argv")" "--permission-mode"$'\n'"auto" "--stage development: --permission-mode auto"
  else
    assert_not_contains "$(file_of "$case_dir/claude.argv")" "--permission-mode" "--stage $stage: sem --permission-mode"
  fi
done
assert_not_exists "$TEST_TMP/resume_stage_po/logs" "retomada: nenhum log de prompt"
# Recusas dos argumentos: saída 1, o uso, nada chamado e nada criado no projeto.
case_dir="$TEST_TMP/resume_args"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
r="--resume $SESSION_ID --name x"
for args in "--resume" "$r" "$r --stage po" "$r --ticket-id NS-1" "$r --stage xpto --ticket-id NS-1" "$r --stage PO --ticket-id NS-1" \
  "$r --stage po_jira --ticket-id NS-1" "$r --stage po --ticket-id a/b" "$r --stage po --ticket-id .." "$r --stage po --opened-id a/b --ticket-id NS-1" \
  "$r --stage po --ticket-id NS-1 --stage review" "$r --stage po --ticket-id NS-1 --name y" "$r --stage po --ticket-id NS-1 --foo" \
  "$r --stage po --ticket-id NS-1 --type po" "$r --stage po --ticket-id NS-1 --session-id $SESSION_ID" "$r --stage po --ticket-id NS-1 --check" \
  "$r --stage po --ticket-id" "$r --stage po --ticket-id NS-1 --resume $SESSION_ID" "--session-id $SESSION_ID --name x --type po --resume $SESSION_ID"; do
  rm -f "$case_dir/order"
  # Lista de propósito: cada palavra é um argumento.
  # shellcheck disable=SC2086
  run_agent "$case_dir" "$proj" -- $args
  assert_eq "1" "$(file_of "$case_dir/rc")" "argumentos '$args': sai com 1"
  assert_contains "$(file_of "$case_dir/err")" "Erro: " "argumentos '$args': Erro: no stderr"
  assert_contains "$(file_of "$case_dir/err")" "$USAGE" "argumentos '$args': o uso no stderr"
  assert_eq "" "$(file_of "$case_dir/order")" "argumentos '$args': nada é chamado"
done
for empty_case in resume name ticket; do
  rm -f "$case_dir/order"
  case "$empty_case" in
    resume) run_agent "$case_dir" "$proj" -- --resume "" --name x --stage po --ticket-id NS-1 ;;
    name) run_agent "$case_dir" "$proj" -- --resume "$SESSION_ID" --name "" --stage po --ticket-id NS-1 ;;
    ticket) run_agent "$case_dir" "$proj" -- --resume "$SESSION_ID" --name x --stage po --ticket-id "" ;;
  esac
  assert_eq "1" "$(file_of "$case_dir/rc")" "valor vazio ($empty_case): sai com 1"
  assert_eq "" "$(file_of "$case_dir/order")" "valor vazio ($empty_case): nada é chamado"
done
assert_not_exists "$proj/.nick/.gitignore" "argumentos inválidos da retomada: nada criado no projeto"
rm -f "$case_dir/order"
run_agent "$case_dir" "$proj" -- --ticket-id NS-2 --stage review --opened-id NS-1 --name "$AGENT_NAME" --resume "$SESSION_ID"
assert_eq "0" "$(file_of "$case_dir/rc")" "controle positivo: os argumentos da retomada em qualquer ordem também valem"
assert_contains "$(file_of "$case_dir/claude.argv")" ".nick/docs/NS-2/" "controle positivo: em qualquer ordem, o aviso do ID novo"

echo
echo "== --resume com --no-jail: só desliga a jail nesta abertura, depois do jail_check (NS-57) =="
# Jail ligada + --no-jail: o jail_check roda (a checagem pelo ai-jail), mas o claude sai direto,
# sem o ai-jail e sem o aviso da jail.
case_dir="$TEST_TMP/resume_no_jail_on"
proj="$(new_project "$case_dir" "${jail_on_conf[@]}")"
resume "$case_dir" "$proj" po NS-1 NS-1 -- --no-jail
assert_eq "0" "$(file_of "$case_dir/rc")" "--no-jail com a jail ligada: sai com 0$(file_of "$case_dir/err")"
assert_not_exists "$case_dir/jail.argv" "--no-jail com a jail ligada: o ai-jail não executa o claude"
assert_eq "ai-jail -- true"$'\n'"claude" "$(file_of "$case_dir/order")" "--no-jail com a jail ligada: o jail_check ainda roda, e depois o claude direto"
assert_eq "$(expected_resume_argv "$case_dir" false "" "" po "")" "$(file_of "$case_dir/claude.argv")" \
  "--no-jail com a jail ligada: o argv da retomada sem a jail (sem o aviso da jail)"
assert_contains "$(file_of "$case_dir/out")" "Jail (ai-jail): desligada" "--no-jail com a jail ligada: o jail_print_status diz desligada"
assert_not_contains "$(file_of "$case_dir/out")" "Jail (ai-jail): ativa" "--no-jail com a jail ligada: o jail_print_status não diz ativa"
assert_eq "PWD=$proj" "$(env_pwd "$case_dir")" "--no-jail: a retomada roda com o cwd no projeto"
assert_exists "$proj/.nick/.gitignore" "--no-jail: a retomada roda o config_dir_prepare"
# Jail ligada + --no-jail + ID mudado: só a instrução e o aviso do ID.
case_dir="$TEST_TMP/resume_no_jail_on_id"
proj="$(new_project "$case_dir" "${jail_on_conf[@]}")"
resume "$case_dir" "$proj" review NS-1 NS-9 -- --no-jail
assert_eq "$(expected_resume_argv "$case_dir" false "" "" review "$(id_notice NS-1 NS-9)")" "$(file_of "$case_dir/claude.argv")" \
  "--no-jail com a jail ligada, ID mudou: a instrução e o aviso do ID, sem o aviso da jail"
assert_not_exists "$case_dir/jail.argv" "--no-jail, ID mudou: o ai-jail não executa o claude"
# Jail desligada + --no-jail: inócuo, o mesmo argv que sem a flag.
case_dir="$TEST_TMP/resume_no_jail_off"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
resume "$case_dir" "$proj" development NS-1 NS-1
without_flag="$(file_of "$case_dir/claude.argv")"
rm -f "$case_dir/claude.argv" "$case_dir/order"
resume "$case_dir" "$proj" development NS-1 NS-1 -- --no-jail
assert_eq "0" "$(file_of "$case_dir/rc")" "--no-jail com a jail desligada: sai com 0"
assert_eq "$without_flag" "$(file_of "$case_dir/claude.argv")" "--no-jail com a jail desligada: o mesmo argv que sem a flag"
assert_eq "$(expected_resume_argv "$case_dir" false "" "" development "")" "$(file_of "$case_dir/claude.argv")" "--no-jail com a jail desligada: o argv da retomada sem jail"
assert_eq "claude" "$(file_of "$case_dir/order")" "--no-jail com a jail desligada: só o claude, sem checagem"
# Em qualquer posição entre as opções: antes do --resume, no meio e no fim.
for position in first middle last; do
  case_dir="$TEST_TMP/resume_no_jail_pos_$position"
  proj="$(new_project "$case_dir" "${jail_on_conf[@]}")"
  case "$position" in
    first) run_agent "$case_dir" "$proj" -- --no-jail --resume "$SESSION_ID" --name "$AGENT_NAME" --stage po --ticket-id NS-1 ;;
    middle) run_agent "$case_dir" "$proj" -- --resume "$SESSION_ID" --name "$AGENT_NAME" --no-jail --stage po --ticket-id NS-1 ;;
    last) run_agent "$case_dir" "$proj" -- --resume "$SESSION_ID" --name "$AGENT_NAME" --stage po --ticket-id NS-1 --no-jail ;;
  esac
  assert_eq "0" "$(file_of "$case_dir/rc")" "--no-jail ($position): sai com 0$(file_of "$case_dir/err")"
  assert_eq "$(expected_resume_argv "$case_dir" false "" "" po "")" "$(file_of "$case_dir/claude.argv")" "--no-jail ($position): o argv da retomada sem a jail"
  assert_not_exists "$case_dir/jail.argv" "--no-jail ($position): o ai-jail não executa o claude"
done
# Um nome "--no-jail" é valor do --name, e não a flag: a jail continua.
case_dir="$TEST_TMP/resume_no_jail_as_name"
proj="$(new_project "$case_dir" "${jail_on_conf[@]}")"
run_agent "$case_dir" "$proj" -- --resume "$SESSION_ID" --name --no-jail --stage po --ticket-id NS-1
assert_eq "0" "$(file_of "$case_dir/rc")" "--name --no-jail: sai com 0$(file_of "$case_dir/err")"
assert_exists "$case_dir/jail.argv" "--name --no-jail: é o nome, e a retomada vai pelo ai-jail"
assert_eq "--name"$'\n'"--no-jail" "$(tail -n 2 "$case_dir/claude.argv" 2> /dev/null || true)" "--name --no-jail: o nome do agente é --no-jail"
# Recusas: repetido, com valor, no lançamento e no --check.
case_dir="$TEST_TMP/resume_no_jail_args"
proj="$(new_project "$case_dir" "${jail_on_conf[@]}")"
r="--resume $SESSION_ID --name x --stage po --ticket-id NS-1"
for args in "$r --no-jail --no-jail" "--no-jail $r --no-jail" "$r --no-jail x"; do
  rm -f "$case_dir/order"
  # Lista de propósito: cada palavra é um argumento.
  # shellcheck disable=SC2086
  run_agent "$case_dir" "$proj" -- $args
  assert_eq "1" "$(file_of "$case_dir/rc")" "argumentos '$args': sai com 1"
  assert_contains "$(file_of "$case_dir/err")" "$USAGE" "argumentos '$args': o uso no stderr"
  assert_eq "" "$(file_of "$case_dir/order")" "argumentos '$args': nada é chamado"
done
# Lista de propósito: cada palavra é um argumento.
# shellcheck disable=SC2086
run_agent "$case_dir" "$proj" -- $r --no-jail --no-jail
assert_contains "$(file_of "$case_dir/err")" "o --no-jail foi repetido." "--no-jail repetido: a recusa diz por quê"
rm -f "$case_dir/order"
mapfile -t no_jail_launch < <(launch_args "$case_dir")
run_agent "$case_dir" "$proj" -- "${no_jail_launch[@]}" --no-jail
assert_eq "1" "$(file_of "$case_dir/rc")" "--no-jail no lançamento (--session-id): sai com 1"
assert_contains "$(file_of "$case_dir/err")" "argumento desconhecido: '--no-jail'" "--no-jail no lançamento: argumento desconhecido (o modo de lançamento não muda)"
assert_eq "" "$(file_of "$case_dir/order")" "--no-jail no lançamento: nada é chamado"
for refused in "--check --no-jail" "--jira-url --no-jail"; do
  # Lista de propósito: cada palavra é um argumento.
  # shellcheck disable=SC2086
  run_agent "$case_dir" "$proj" -- $refused
  assert_eq "1" "$(file_of "$case_dir/rc")" "'$refused': sai com 1"
  assert_contains "$(file_of "$case_dir/err")" "não aceita outros argumentos." "'$refused': recusado, como hoje"
done
assert_not_exists "$proj/.nick/.gitignore" "argumentos inválidos do --no-jail: nada criado no projeto"
# Jail ligada e quebrada + --no-jail: a falha do jail_check, sem fallback (ABOUT.md, D3 do NS-57).
jail_fail no_jail resume_no_jail "ai-jail não encontrado no PATH." PATH="$min_bin" -- JAIL_ENABLED='"true"'
jail_fail old_version resume_no_jail "versão do ai-jail não suportada: encontrada 2.14.0" FAKE_JAIL_VERSION=2.14.0 -- JAIL_ENABLED='"true"'
jail_fail bad_clipboard resume_no_jail "JAIL_CLIPBOARD=\"xyz\" em" -- JAIL_ENABLED='"true"' JAIL_CLIPBOARD='"xyz"'
# O uso cita a flag.
assert_contains "$USAGE" "(--ticket-id <id> | --epic-id <id>) [--no-jail]" "guarda: o uso desta suíte cita o --no-jail da retomada"

echo
echo "== --resume com --epic-id: o agente de um épico (NS-40) =="
# O aviso do ID novo de um épico, escrito aqui à mão (o texto é do binário, nick/src/prompt.rs).
epic_id_notice() {
  printf 'O ID deste épico mudou de %s para %s depois que esta conversa começou. A pasta do épico agora é .nick/docs/%s/ (antes era .nick/docs/%s/): use o caminho novo para o plano e os artefatos.' "$1" "$2" "$2" "$1"
}
# resume_epic <case_dir> <cwd> <stage> <opened> <epic> [VAR=valor...]: o resume com --epic-id.
resume_epic() {
  local case_dir="$1" cwd="$2" stage="$3" opened="$4" epic="$5" args
  shift 5
  args=(--resume "$SESSION_ID" --name "$AGENT_NAME" --stage "$stage")
  [ -n "$opened" ] && args+=(--opened-id "$opened")
  args+=(--epic-id "$epic")
  run_agent "$case_dir" "$cwd" "$@" -- "${args[@]}"
}
# Jail ligada, o ID do épico mudou: o aviso da jail e o do épico num --append-system-prompt só.
case_dir="$TEST_TMP/resume_epic_jail_on_id"
proj="$(new_project "$case_dir" "${jail_on_conf[@]}")"
resume_epic "$case_dir" "$proj" tech_leader EPIC-1 EPIC-2
hosts="$(hosts_of "$case_dir" true true "$hosts_example")"
assert_eq "0" "$(file_of "$case_dir/rc")" "--epic-id com a jail ligada: sai com 0$(file_of "$case_dir/err")"
assert_eq "$(expected_resume_argv "$case_dir" true "$hosts" "$ports_example" tech_leader "$(epic_id_notice EPIC-1 EPIC-2)")" "$(file_of "$case_dir/claude.argv")" \
  "--epic-id, ID mudou: a instrução, o aviso da jail e o aviso do épico, separados por uma linha em branco, num --append-system-prompt só"
assert_eq "1" "$(grep -cx -- '--append-system-prompt' "$case_dir/claude.argv" || true)" "--epic-id: um único --append-system-prompt"
assert_contains "$(file_of "$case_dir/claude.argv")" "O ID deste épico mudou" "--epic-id: o texto do épico"
assert_not_contains "$(file_of "$case_dir/claude.argv")" "O ID deste ticket" "--epic-id: não o texto do ticket"
# Jail desligada: só o aviso do épico, ou nenhum com o mesmo ID (ou sem --opened-id).
case_dir="$TEST_TMP/resume_epic_jail_off_id"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
resume_epic "$case_dir" "$proj" po 3f9a0c7e NS-28
assert_eq "$(expected_resume_argv "$case_dir" false "" "" po "$(epic_id_notice 3f9a0c7e NS-28)")" "$(file_of "$case_dir/claude.argv")" \
  "--epic-id com a jail desligada, ID mudou: a instrução e o aviso do épico"
for same_case in "EPIC-1|EPIC-1" "|EPIC-1"; do
  IFS='|' read -r same_opened same_epic <<< "$same_case"
  case_dir="$TEST_TMP/resume_epic_same_${same_opened:-sem}"
  proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
  resume_epic "$case_dir" "$proj" po "$same_opened" "$same_epic"
  assert_eq "$(expected_resume_argv "$case_dir" false "" "" po "")" "$(file_of "$case_dir/claude.argv")" \
    "--epic-id $same_epic, --opened-id '${same_opened}': só a instrução"
  assert_not_contains "$(file_of "$case_dir/claude.argv")" ".nick/docs/" "--epic-id $same_epic, --opened-id '${same_opened}': sem o aviso do épico"
done
# Recusas: os dois juntos, nenhum, repetido, sem valor, inválido e vazio.
case_dir="$TEST_TMP/resume_epic_args"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
r="--resume $SESSION_ID --name x --stage po"
for args in "$r --ticket-id NS-1 --epic-id E-1" "$r --epic-id E-1 --ticket-id NS-1" "$r" "$r --epic-id E-1 --epic-id E-2" \
  "$r --epic-id" "$r --epic-id a/b" "$r --epic-id .." "$r --opened-id a/b --epic-id E-1"; do
  rm -f "$case_dir/order"
  # Lista de propósito: cada palavra é um argumento.
  # shellcheck disable=SC2086
  run_agent "$case_dir" "$proj" -- $args
  assert_eq "1" "$(file_of "$case_dir/rc")" "argumentos '$args': sai com 1"
  assert_contains "$(file_of "$case_dir/err")" "$USAGE" "argumentos '$args': o uso no stderr"
  assert_eq "" "$(file_of "$case_dir/order")" "argumentos '$args': nada é chamado"
done
run_agent "$case_dir" "$proj" -- --resume "$SESSION_ID" --name x --stage po --ticket-id NS-1 --epic-id E-1
assert_contains "$(file_of "$case_dir/err")" "informe só um dos dois: --ticket-id ou --epic-id." "os dois juntos: a recusa diz por quê"
run_agent "$case_dir" "$proj" -- --resume "$SESSION_ID" --name x --stage po
assert_contains "$(file_of "$case_dir/err")" "informe o --ticket-id <id> ou o --epic-id <id>." "nenhum dos dois: a recusa diz por quê"
rm -f "$case_dir/order"
run_agent "$case_dir" "$proj" -- --resume "$SESSION_ID" --name x --stage po --epic-id ""
assert_eq "1" "$(file_of "$case_dir/rc")" "--epic-id vazio: sai com 1"
assert_eq "" "$(file_of "$case_dir/order")" "--epic-id vazio: nada é chamado"
assert_not_exists "$proj/.nick/.gitignore" "argumentos inválidos do --epic-id: nada criado no projeto"
run_agent "$case_dir" "$proj" -- --epic-id E-2 --stage po --opened-id E-1 --name "$AGENT_NAME" --resume "$SESSION_ID"
assert_eq "0" "$(file_of "$case_dir/rc")" "controle positivo: --epic-id em qualquer ordem também vale"
assert_contains "$(file_of "$case_dir/claude.argv")" "A pasta do épico agora é .nick/docs/E-2/" "controle positivo: o aviso do épico"

echo
echo "== a instrução de permissão (NS-41): um único --append-system-prompt, começando por ela, em todo lançamento e retomada =="
# notice_checks <case_dir> <label> <expected argv>: o argv inteiro bate com o esperado, há
# exatamente um --append-system-prompt e o valor dele começa pela instrução (calculada pela lib).
notice_checks() {
  local case_dir="$1" label="$2" expected="$3" argv notice_value instruction
  argv="$(file_of "$case_dir/claude.argv")"
  instruction="$(permission_notice "$case_dir")"
  assert_eq "0" "$(file_of "$case_dir/rc")" "$label: sai com 0$(file_of "$case_dir/err")"
  assert_eq "$expected" "$argv" "$label: o argv inteiro"
  assert_eq "1" "$(grep -cx -- '--append-system-prompt' <<< "$argv" || true)" "$label: exatamente um --append-system-prompt"
  notice_value="${argv#*$'\n'--append-system-prompt$'\n'}"
  assert_eq "$instruction" "${notice_value:0:${#instruction}}" "$label: o --append-system-prompt começa pela instrução de permissão"
}
for notice_jail in false true; do
  if [ "$notice_jail" = "true" ]; then
    notice_conf=("${jail_on_conf[@]}")
  else
    notice_conf=(JAIL_ENABLED='"false"')
  fi
  for type in "${ALL_TYPES[@]}"; do
    case_dir="$TEST_TMP/notice_launch_${notice_jail}_$type"
    proj="$(new_project "$case_dir" "${notice_conf[@]}")"
    launch "$case_dir" "$proj" -- "$type"
    if [ "$notice_jail" = "true" ]; then
      hosts="$(hosts_of "$case_dir" true true "$hosts_example")"
      expected="$(expected_claude_argv "$case_dir" true "$hosts" "$ports_example" "$type")"
    else
      expected="$(expected_claude_argv "$case_dir" false "" "" "$type")"
    fi
    notice_checks "$case_dir" "lançamento --type $type, jail $notice_jail" "$expected"
  done
  for stage in po tech_leader development review; do
    case_dir="$TEST_TMP/notice_resume_${notice_jail}_$stage"
    proj="$(new_project "$case_dir" "${notice_conf[@]}")"
    resume "$case_dir" "$proj" "$stage" NS-1 NS-1
    if [ "$notice_jail" = "true" ]; then
      hosts="$(hosts_of "$case_dir" true true "$hosts_example")"
      expected="$(expected_resume_argv "$case_dir" true "$hosts" "$ports_example" "$stage" "")"
    else
      expected="$(expected_resume_argv "$case_dir" false "" "" "$stage" "")"
    fi
    notice_checks "$case_dir" "retomada --stage $stage, jail $notice_jail" "$expected"
  done
  case_dir="$TEST_TMP/notice_epic_$notice_jail"
  proj="$(new_project "$case_dir" "${notice_conf[@]}")"
  resume_epic "$case_dir" "$proj" development EPIC-1 EPIC-1
  if [ "$notice_jail" = "true" ]; then
    hosts="$(hosts_of "$case_dir" true true "$hosts_example")"
    expected="$(expected_resume_argv "$case_dir" true "$hosts" "$ports_example" development "")"
  else
    expected="$(expected_resume_argv "$case_dir" false "" "" development "")"
  fi
  notice_checks "$case_dir" "retomada --epic-id, jail $notice_jail" "$expected"
done
# Guarda: a instrução calculada pela lib não está vazia (senão o "começa por" passaria à toa).
assert_eq "com texto" "$([ -n "$(permission_notice "$TEST_TMP")" ] && echo 'com texto' || echo 'vazia')" "guarda: claude_permission_notice imprime a instrução"

echo
echo "== resume-notice da ponte: o texto do ticket byte a byte, e o do épico (NS-40, NS-78) =="
# notice_of <args...>: a saída da ponte (nick __bridge prompt resume-notice <args>), sem o \n do
# fim (que o $(...) tira, como o launcher).
notice_of() {
  "$NICK_BIN_PATH" __bridge prompt resume-notice "$@"
}
assert_eq "$(id_notice NS-1 NS-9)" "$(notice_of NS-1 NS-9 ticket)" "com ticket: o texto do ticket de hoje, byte a byte"
assert_eq "$(epic_id_notice E-1 E-2)" "$(notice_of E-1 E-2 epic)" "com epic: o texto do épico"
# Até o NS-78 o terceiro argumento era opcional (o ticket); o launcher sempre o passa, e a ponte o
# exige: sem ele, o erro de uso interno, com o código 2.
notice_rc=0
notice_of NS-1 NS-9 > /dev/null 2>&1 || notice_rc=$?
assert_eq "2" "$notice_rc" "sem o terceiro argumento: erro de uso da ponte (código 2)"

echo
echo "== NICK_BIN (NS-77): a configuração é lida pelo binário nick, que nunca chega ao claude =="
nick_bin_error="Erro: o bin/nick-agent precisa do binário nick (NICK_BIN), que o nick sempre informa. Abra o agente pelo nick."
nb_dir="$TEST_TMP/nick_bin"
mkdir -p "$nb_dir"
: > "$nb_dir/not_executable"
for nb_case in unset empty relative not_executable missing; do
  case "$nb_case" in
    unset) nb_env=(UNSET:NICK_BIN) ;;
    empty) nb_env=(NICK_BIN=) ;;
    relative) nb_env=(NICK_BIN=nick) ;;
    not_executable) nb_env=(NICK_BIN="$nb_dir/not_executable") ;;
    missing) nb_env=(NICK_BIN="$nb_dir/nao-existe") ;;
  esac
  for nb_mode in --check --jira-url launch; do
    case_dir="$TEST_TMP/nick_bin_${nb_case}_${nb_mode#--}"
    proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
    if [ "$nb_mode" = "launch" ]; then
      launch "$case_dir" "$proj" "${nb_env[@]}"
    else
      run_agent "$case_dir" "$proj" "${nb_env[@]}" -- "$nb_mode"
    fi
    label="NICK_BIN $nb_case ($nb_mode)"
    assert_eq "1" "$(file_of "$case_dir/rc")" "$label: sai com 1"
    assert_eq "$nick_bin_error" "$(file_of "$case_dir/err")" "$label: a mensagem exata"
    assert_eq "" "$(file_of "$case_dir/out")" "$label: nada no stdout"
    assert_eq "" "$(file_of "$case_dir/order")" "$label: nem o ai-jail nem o claude"
  done
done
# NS-78: o --render e o --resume chamam a ponte já para validar o ID (jira-id-valid), então sem o
# binário eles param com a mesma mensagem antes de qualquer validação do ID, mesmo inválido.
for nb_case in unset empty relative not_executable missing; do
  case "$nb_case" in
    unset) nb_env=(UNSET:NICK_BIN) ;;
    empty) nb_env=(NICK_BIN=) ;;
    relative) nb_env=(NICK_BIN=nick) ;;
    not_executable) nb_env=(NICK_BIN="$nb_dir/not_executable") ;;
    missing) nb_env=(NICK_BIN="$nb_dir/nao-existe") ;;
  esac
  for nb_id in SC-1 a/b; do
    for nb_mode in render resume; do
      case_dir="$TEST_TMP/nick_bin_${nb_case}_${nb_mode}_${nb_id//\//_}"
      proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
      if [ "$nb_mode" = "render" ]; then
        run_agent "$case_dir" "$proj" "${nb_env[@]}" -- --render development --jira-id "$nb_id"
      else
        resume "$case_dir" "$proj" development "" "$nb_id" "${nb_env[@]}"
      fi
      label="NICK_BIN $nb_case (--$nb_mode, ID $nb_id)"
      assert_eq "1" "$(file_of "$case_dir/rc")" "$label: sai com 1"
      assert_eq "$nick_bin_error" "$(file_of "$case_dir/err")" "$label: a mensagem exata do binário (antes da do ID)"
      assert_eq "" "$(file_of "$case_dir/out")" "$label: nada no stdout"
      assert_eq "" "$(file_of "$case_dir/order")" "$label: nem o ai-jail nem o claude"
    done
  done
done
# NS-78 (review, item 2): o NICK_BIN só é exigido na hora de validar o ID (check_jira_id); antes
# disso, as recusas das respostas vêm como sempre, mesmo sem ele (aqui, um tipo sem ID).
case_dir="$TEST_TMP/nick_bin_unset_render_po_missing"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
run_agent "$case_dir" "$proj" UNSET:NICK_BIN -- --render po --description "texto"
assert_eq "1" "$(file_of "$case_dir/rc")" "sem NICK_BIN, --render po sem o título: sai com 1"
assert_eq "Erro: falta a resposta --title do tipo 'po'." "$(file_of "$case_dir/err" | head -n 1)" "sem NICK_BIN, --render po sem o título: a recusa da resposta, não a do binário"
# NS-78: uma ponte que falha no jira-id-valid (código diferente de 0 e de 1) nunca vira "ID
# inválido": o launcher sai com 1 e o stderr é o da ponte. O nick falso repassa o resto ao real.
broken_bridge="$nb_dir/broken_bridge"
cat > "$broken_bridge" << FAKE
#!/usr/bin/env bash
if [ "\$2" = "prompt" ] && [ "\$3" = "jira-id-valid" ]; then
  echo "Erro: a ponte quebrou." >&2
  exit 3
fi
exec '$NICK_BIN_PATH' "\$@"
FAKE
chmod +x "$broken_bridge"
# Controle: com o código 1 o mesmo falso é "ID inválido".
invalid_bridge="$nb_dir/invalid_bridge"
sed 's/exit 3/exit 1/; s/echo "Erro: a ponte quebrou." >\&2/:/' "$broken_bridge" > "$invalid_bridge"
chmod +x "$invalid_bridge"
invalid_id_error="Erro: ID do Jira inválido: não pode ter /, .., espaço nem caractere de controle (ele vira o nome da pasta .nick/docs/<ID>/)."
for nb_mode in render resume; do
  for nb_fake in broken invalid; do
    case_dir="$TEST_TMP/nick_bin_${nb_fake}_bridge_$nb_mode"
    proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
    nb_bin="$nb_dir/${nb_fake}_bridge"
    if [ "$nb_mode" = "render" ]; then
      run_agent "$case_dir" "$proj" NICK_BIN="$nb_bin" -- --render development --jira-id SC-1
    else
      resume "$case_dir" "$proj" development "" SC-1 NICK_BIN="$nb_bin"
    fi
    label="ponte $nb_fake no jira-id-valid (--$nb_mode)"
    assert_eq "1" "$(file_of "$case_dir/rc")" "$label: sai com 1"
    assert_eq "" "$(file_of "$case_dir/order")" "$label: nem o ai-jail nem o claude"
    if [ "$nb_fake" = "broken" ]; then
      assert_eq "Erro: a ponte quebrou." "$(file_of "$case_dir/err")" "$label: o stderr é só o da ponte, nunca o do ID inválido"
    else
      assert_eq "$invalid_id_error" "$(file_of "$case_dir/err" | head -n 1)" "controle: com o código 1, a recusa do ID inválido"
    fi
  done
done
# NS-78 (review, item 1): um prompt que não dá para gravar no log nunca abre o agente. O nick
# falso roda o real com o stdout em /dev/full (toda escrita falha) só no prompt render; o resto
# vai direto ao real. Antes, o envsubst falhava com "erro de escrita" e o set -e parava o --render.
full_bridge="$nb_dir/full_bridge"
cat > "$full_bridge" << FAKE
#!/usr/bin/env bash
if [ "\$2" = "prompt" ] && [ "\$3" = "render" ]; then
  exec '$NICK_BIN_PATH' "\$@" > /dev/full
fi
exec '$NICK_BIN_PATH' "\$@"
FAKE
chmod +x "$full_bridge"
case_dir="$TEST_TMP/nick_bin_full_render"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"')"
run_agent "$case_dir" "$proj" NICK_BIN="$full_bridge" -- --render development --jira-id SC-1
assert_eq "1" "$(file_of "$case_dir/rc")" "prompt que não dá para gravar: o --render sai com 1"
assert_contains "$(file_of "$case_dir/err")" "Erro: não consegui escrever a saída: " "prompt que não dá para gravar: o erro da ponte no stderr"
assert_not_contains "$(file_of "$case_dir/out")" "log=" "prompt que não dá para gravar: sem log= (a TUI não abre a prévia)"
assert_eq "" "$(file_of "$case_dir/order")" "prompt que não dá para gravar: nem o ai-jail nem o claude"
# NS-80: os requisitos da jail são da ponte (nick __bridge jail requirements), então o
# --jail-requirements também exige o binário (até o NS-79 ele funcionava sem). A barra do nick, que
# sempre informa o NICK_BIN, não muda; sem ele, o erro do binário e nada no stdout.
nb_uuid="1a2b3c4d-0000-4000-8000-000000000000"
for nb_case in unset relative missing; do
  case "$nb_case" in
    unset) nb_env=(UNSET:NICK_BIN) ;;
    relative) nb_env=(NICK_BIN=nick) ;;
    missing) nb_env=(NICK_BIN="$nb_dir/nao-existe") ;;
  esac
  case_dir="$TEST_TMP/nick_bin_jail_requirements_$nb_case"
  mkdir -p "$case_dir/cwd"
  run_agent "$case_dir" "$case_dir/cwd" "${nb_env[@]}" -- --jail-requirements
  label="--jail-requirements sem NICK_BIN ($nb_case)"
  assert_eq "1|$nick_bin_error" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/err")" "$label: sai com 1 e o erro do binário, exato"
  assert_eq "" "$(file_of "$case_dir/out")" "$label: nada no stdout"
  assert_eq "" "$(file_of "$case_dir/order")" "$label: nem o ai-jail nem o claude"
done
case_dir="$TEST_TMP/nick_bin_jail_requirements_usage"
mkdir -p "$case_dir/cwd"
run_agent "$case_dir" "$case_dir/cwd" UNSET:NICK_BIN -- --jail-requirements extra
assert_eq "1" "$(file_of "$case_dir/rc")" "--jail-requirements com argumento a mais e sem NICK_BIN: sai com 1"
assert_contains "$(file_of "$case_dir/err")" "$USAGE" "--jail-requirements com argumento a mais e sem NICK_BIN: o erro de uso vem antes"
assert_not_contains "$(file_of "$case_dir/err")" "NICK_BIN" "--jail-requirements com argumento a mais e sem NICK_BIN: não fala do binário"
# NS-79: o --has-conversation e o --link-check leem as conversas pela ponte (nick __bridge claude),
# então exigem o binário, depois da validação dos argumentos (o erro de uso vem antes).
for nb_mode in --has-conversation --link-check; do
  for nb_case in unset relative missing; do
    case "$nb_case" in
      unset) nb_env=(UNSET:NICK_BIN) ;;
      relative) nb_env=(NICK_BIN=nick) ;;
      missing) nb_env=(NICK_BIN="$nb_dir/nao-existe") ;;
    esac
    case_dir="$TEST_TMP/nick_bin_conv_${nb_mode#--}_$nb_case"
    mkdir -p "$case_dir/cwd"
    run_agent "$case_dir" "$case_dir/cwd" CLAUDE_CONFIG_DIR="$TEST_TMP/nick_bin_cfg" "${nb_env[@]}" -- "$nb_mode" "$nb_uuid"
    label="$nb_mode sem NICK_BIN ($nb_case)"
    assert_eq "1|$nick_bin_error" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/err")" "$label: sai com 1 e o erro do binário, exato"
    assert_eq "" "$(file_of "$case_dir/out")" "$label: nada no stdout"
  done
  case_dir="$TEST_TMP/nick_bin_conv_${nb_mode#--}_usage"
  mkdir -p "$case_dir/cwd"
  run_agent "$case_dir" "$case_dir/cwd" UNSET:NICK_BIN -- "$nb_mode" "$nb_uuid" extra
  assert_eq "1" "$(file_of "$case_dir/rc")" "$nb_mode com argumento a mais e sem NICK_BIN: sai com 1"
  assert_contains "$(file_of "$case_dir/err")" "$USAGE" "$nb_mode com argumento a mais e sem NICK_BIN: o erro de uso vem antes"
  assert_not_contains "$(file_of "$case_dir/err")" "NICK_BIN" "$nb_mode com argumento a mais e sem NICK_BIN: não fala do binário"
  case_dir="$TEST_TMP/nick_bin_conv_${nb_mode#--}_with"
  mkdir -p "$case_dir/cwd"
  run_agent "$case_dir" "$case_dir/cwd" CLAUDE_CONFIG_DIR="$TEST_TMP/nick_bin_cfg" -- "$nb_mode" "$nb_uuid"
  assert_eq "0" "$(file_of "$case_dir/rc")" "controle positivo: $nb_mode com o NICK_BIN sai com 0"
done
# A leitura é a do binário: um nick falso que responde outra JIRA_URL muda a saída do --check.
fake_reader="$nb_dir/fake_nick"
# NS-79: a peça claude (as regras) vai para o binário real, também registrada; NS-80: a peça jail
# também.
cat > "$fake_reader" << FAKE
#!/usr/bin/env bash
printf '%s\n' "\$*" >> "\${0%/*}/fake_nick.argv"
[ "\$2" = "claude" ] && exec '$NICK_BIN_PATH' "\$@"
[ "\$2" = "jail" ] && exec '$NICK_BIN_PATH' "\$@"
case "\$3" in
  load) printf '%s\n' 'JIRA_URL=do-binario' ;;
esac
FAKE
chmod +x "$fake_reader"
case_dir="$TEST_TMP/nick_bin_fake_reader"
proj="$(new_project "$case_dir" JAIL_ENABLED='"false"' 'JIRA_URL="do-arquivo"')"
run_agent "$case_dir" "$proj" NICK_BIN="$fake_reader" -- --check
assert_eq "0|jail=false"$'\n'"jira=false"$'\n'"sentry=false"$'\n'"jira_url=do-binario" "$(file_of "$case_dir/rc")|$(file_of "$case_dir/out")" "um NICK_BIN falso: o --check mostra o valor que o binário deu"
# A leitura falsa só dá a JIRA_URL: as chaves da jail ficam vazias (o "$*" junta os argumentos por
# espaço: os hosts são " ", os dos MCPs vazios e um espaço).
assert_eq "__bridge config legacy-check $proj"$'\n'"__bridge config load $proj/.nick/nick.conf"$'\n'"__bridge jail mcp-hosts  "$'\n'"__bridge jail check      $proj/.nick/nick.conf true"$'\n'"__bridge claude settings" "$(file_of "$nb_dir/fake_nick.argv")" "um NICK_BIN falso: o launcher chama a checagem do antigo, a leitura, os hosts e a checagem da jail (NS-80) e as regras do claude (NS-79), nessa ordem"
# O NICK_BIN não chega ao claude (fora e dentro da jail).
for nb_jail in false true; do
  case_dir="$TEST_TMP/nick_bin_env_$nb_jail"
  proj="$(new_project "$case_dir" "JAIL_ENABLED=\"$nb_jail\"")"
  launch "$case_dir" "$proj"
  assert_eq "0" "$(file_of "$case_dir/rc")" "jail=$nb_jail: o agente abre com o NICK_BIN"
  assert_contains "$(file_of "$case_dir/claude.env")" "PWD=" "jail=$nb_jail: o claude falso gravou o ambiente (amostra não vazia)"
  assert_eq "" "$(grep '^NICK_BIN=' "$case_dir/claude.env" 2> /dev/null || true)" "jail=$nb_jail: o ambiente do claude não tem NICK_BIN"
done

echo
echo "== estrutura do launcher =="
launcher_code="$(code_lines "$LAUNCHER")"
assert_contains "$(head -n 1 "$LAUNCHER")" "#!/usr/bin/env bash" "o launcher é um script bash (shebang)"
assert_eq "set -euo pipefail" "$(printf '%s\n' "$launcher_code" | grep -v '^[[:space:]]*$' | sed -n 1p)" "a 1ª linha de código depois do shebang (e do cabeçalho) é set -euo pipefail"
assert_eq "x" "$([ -x "$LAUNCHER" ] && echo x || true)" "o launcher tem bit de execução (como o bin/nick-init)"
# shellcheck disable=SC2016
assert_eq 'source "$SCRIPT_DIR/../lib/config/config.sh"'$'\n''source "$SCRIPT_DIR/../lib/config/keys.sh"'$'\n''source "$SCRIPT_DIR/../lib/config/bridge.sh"' \
  "$(printf '%s\n' "$launcher_code" | grep -E '^[[:space:]]*(source|\.)[[:space:]]' || true)" "as únicas linhas source são as três da lib/config/ (com a ponte da configuração, NS-77), na ordem de sempre (NS-78: sem o auto_scrum/prompt.sh, o prompt é da ponte; NS-79: sem a lib/claude/; NS-80: sem a lib/jail/, a jail é da ponte)"
assert_eq "config_register_nick_keys" "$(printf '%s\n' "$launcher_code" | grep -v '^[[:space:]]*$' | grep -A1 'lib/config/bridge.sh"$' | tail -n 1)" \
  "config_register_nick_keys vem logo depois das linhas source, no topo (fora de função)"
assert_eq "" "$(claude_command_lines "$LAUNCHER")" "nenhuma linha de código chama claude ou ai-jail fora das duas do ponto único de lançamento"
# shellcheck disable=SC2016
assert_eq "1|1" "$(printf '%s\n' "$launcher_code" | grep -cxF '    exec ai-jail "${options[@]}" -- claude "${claude_args[@]}" "$@"' || true)|$(printf '%s\n' "$launcher_code" | grep -cxF '  exec claude "${claude_args[@]}" "$@"' || true)" \
  "o ponto único de lançamento: uma linha exec ai-jail <opções> -- claude e uma exec claude"
# NS-57: o --no-jail só existe na retomada (resume_mode), no despacho (launch_kind) e no uso
# (usage_error); o JAIL_ENABLED="false" do override aparece uma única vez, no resume_mode, depois
# do load_and_check.
# code_lines_by_function <file>: cada linha de código de <file> como "<função>|<linha>" (a função
# é a do bloco "nome() {" ... "}" em que a linha está; vazia fora de função).
code_lines_by_function() {
  awk '/^[[:space:]]*#/ { next } /^[a-z_]+\(\) \{/ { fn = $1; sub(/\(\)/, "", fn) } { print fn "|" $0 } /^\}/ { fn = "" }' "$1"
}
# shellcheck disable=SC2016
assert_eq "exec_claude|exec_claude" "$(code_lines_by_function "$LAUNCHER" | grep -E '^[a-z_]*\|[[:space:]]*exec (ai-jail|claude) ' | cut -d'|' -f1 | tr '\n' '|' | sed 's/|$//')" \
  "as duas linhas exec ficam no exec_claude"
# NS-80: com a jail ligada, só as opções do binário lançam o ai-jail (a defesa das opções vazias).
exec_body="$(code_lines_by_function "$LAUNCHER" | grep '^exec_claude|' | cut -d'|' -f2-)"
# shellcheck disable=SC2016
assert_contains "$exec_body" 'mapfile -d '"''"' -t options < <("$AGENT_NICK_BIN" __bridge jail options ' "o exec_claude lê as opções da ponte separadas por NUL (B2)"
# shellcheck disable=SC2016
assert_contains "$exec_body" '[ "${options[0]}" != "--no-save-config" ]' "o exec_claude recusa opções que não começam por --no-save-config"
no_jail_functions="$(code_lines_by_function "$LAUNCHER" | grep -F -- '--no-jail' | cut -d'|' -f1 | sort -u | tr '\n' ' ')"
assert_contains "$no_jail_functions" "resume_mode" "guarda: o --no-jail aparece no resume_mode"
assert_eq "" "$(printf '%s' "$no_jail_functions" | tr ' ' '\n' | grep -vxE 'resume_mode|launch_kind|usage_error|' || true)" \
  "o --no-jail só aparece no resume_mode, no launch_kind e no usage_error"
printf '%s\n' 'resume_mode() {' '  x --no-jail' '}' 'launch_mode() {' '  y --no-jail' '}' > "$TEST_TMP/sample_fn.sh"
assert_eq "launch_mode resume_mode " "$(code_lines_by_function "$TEST_TMP/sample_fn.sh" | grep -F -- '--no-jail' | cut -d'|' -f1 | sort -u | tr '\n' ' ')" \
  "controle positivo: o filtro acha o --no-jail em cada função"
override_lines="$(code_lines_by_function "$LAUNCHER" | grep -F 'JAIL_ENABLED="false"' || true)"
assert_eq "1" "$(printf '%s' "$override_lines" | grep -c . || true)" "o JAIL_ENABLED=\"false\" do override aparece uma única vez no código"
assert_eq "resume_mode" "$(printf '%s' "$override_lines" | cut -d'|' -f1)" "o JAIL_ENABLED=\"false\" fica no resume_mode"
resume_body="$(code_lines_by_function "$LAUNCHER" | grep '^resume_mode|' | cut -d'|' -f2-)"
load_line="$(printf '%s\n' "$resume_body" | grep -n '^[[:space:]]*load_and_check$' | cut -d: -f1)"
override_line="$(printf '%s\n' "$resume_body" | grep -n 'JAIL_ENABLED="false"' | cut -d: -f1)"
if [ -n "$load_line" ] && [ -n "$override_line" ] && [ "$override_line" -gt "$load_line" ]; then
  echo "  OK: o JAIL_ENABLED=\"false\" vem depois do load_and_check (o jail_check roda com a jail do projeto)"
else
  echo "  FAIL: o JAIL_ENABLED=\"false\" vem depois do load_and_check (load_and_check: '$load_line', override: '$override_line')"
  failures=$((failures + 1))
fi
sample="$TEST_TMP/sample.sh"
# Aspas simples intencionais: é texto de código bash, comparado literalmente.
# shellcheck disable=SC2016
printf '%s\n' '# claude no comentário não conta' 'claude_settings_load NICK_CLAUDE_SETTINGS' 'exec claude --settings "$x"' 'ai-jail -- claude' '    exec ai-jail "${options[@]}" -- claude "${claude_args[@]}" "$@"' '  exec claude "${claude_args[@]}" "$@"' '  exec claude "${claude_args[@]}" "$@" x' '  echo "Erro: o ai-jail de ${AGENT_NICK_BIN//[[:cntrl:]]/?} x" >&2' '  echo "Erro: o ai-jail de $x" >&2' '  s="$("$AGENT_NICK_BIN" __bridge claude settings)" || exit 1' '  "$AGENT_NICK_BIN" __bridge claude settings; claude -p x' '    echo "O nick não abre o claude sem essas regras." >&2' '  echo "x" >&2; claude' '  echo "$(claude)" >&2' > "$sample"
# shellcheck disable=SC2016
assert_eq 'exec claude --settings "$x"'$'\n''ai-jail -- claude'$'\n''  exec claude "${claude_args[@]}" "$@" x'$'\n''  echo "Erro: o ai-jail de $x" >&2'$'\n''  "$AGENT_NICK_BIN" __bridge-claude settings; claude -p x'$'\n''  echo "x" >&2; claude'$'\n''  echo "$(claude)" >&2' "$(claude_command_lines "$sample")" \
  "controle positivo: o filtro acha claude/ai-jail chamados direto e ignora comentário, claude_*, as duas linhas exatas do lançamento, a peça claude da ponte e uma mensagem inteira num echo (mas não um claude depois deles, uma linha de lançamento com algo a mais, nem um \$(...) ou outra variável no echo)"
# --permission-mode: uma única ocorrência no código, condicionada ao development (adaptado no
# NS-35: até o NS-34 o launcher nunca o passava).
# permission_lines <file>: as linhas de código de <file> com --permission-mode.
permission_lines() {
  code_lines "$1" | grep -F -- '--permission-mode' || true
}
# shellcheck disable=SC2016
assert_eq '  [ "$type" = "development" ] && claude_args+=(--permission-mode auto)' "$(permission_lines "$LAUNCHER")" \
  "o launcher passa --permission-mode numa linha só, condicionada a --type development"
# shellcheck disable=SC2016
printf '%s\n' '# --permission-mode no comentário' 'claude_args+=(--permission-mode auto)' '  [ "$type" = "development" ] && claude_args+=(--permission-mode auto)' > "$sample"
# shellcheck disable=SC2016
assert_eq 'claude_args+=(--permission-mode auto)'$'\n''  [ "$type" = "development" ] && claude_args+=(--permission-mode auto)' "$(permission_lines "$sample")" \
  "controle positivo: o filtro acha toda linha de código com --permission-mode (e ignora comentário)"
assert_eq "" "$(printf '%s\n' "$launcher_code" | grep -E '(^|[^A-Z_])CLAUDE_[A-Z_]*=' || true)" "nenhuma global CLAUDE_* atribuída (só NICK_CLAUDE_*)"
# shellcheck disable=SC2016
assert_eq "x" "$(printf '%s\n' 'CLAUDE_X=1' | grep -qE '(^|[^A-Z_])CLAUDE_[A-Z_]*=' && echo x || true)" "controle positivo: o filtro acha CLAUDE_X="
assert_contains "$launcher_code" "__bridge jail mcp-hosts " "os hosts dos MCPs saem da ponte (nick __bridge jail mcp-hosts)"
assert_not_contains "$launcher_code" "mcp.atlassian.com" "o launcher não repete os hosts dos MCPs"
prompt_build_pattern="prompt\\.sh|envsubst|templates/|build_[a-z]+_blocks"
assert_eq "" "$(printf '%s\n' "$launcher_code" | grep -nE "$prompt_build_pattern" || true)" "o launcher não monta prompt por conta própria (sem prompt.sh, envsubst, templates/ nem build_*_blocks: tudo pela ponte, NS-78)"
# Controle positivo do filtro, com as linhas que o launcher tinha antes do NS-78.
# shellcheck disable=SC2016
assert_eq "4" "$(printf '%s\n' 'source "$SCRIPT_DIR/../auto_scrum/prompt.sh"' '  build_prompt_blocks' '  envsubst "$x"' 'render_prompt "$PROMPT_TEMPLATES_DIR" x' '  y="$(templates/x)"' | grep -cE "$prompt_build_pattern" || true)" "controle positivo: o filtro acha o prompt.sh, o build_*_blocks, o envsubst e o templates/"
assert_contains "$launcher_code" "__bridge prompt render" "o prompt é montado pela ponte (nick __bridge prompt render)"
# NS-79: as regras, a instrução do NS-41 e a leitura das conversas são do binário (nick/src/claude/).
claude_lib_pattern='lib/claude|claude\.sh|claude_settings_load|claude_print_settings_error|claude_permission_notice|claude_conversation_|NICK_CLAUDE_PERMISSIONS_FILE|permissions\.json'
assert_eq "" "$(printf '%s\n' "$launcher_code" | grep -nE "$claude_lib_pattern" || true)" "o launcher não carrega nem chama a lib/claude/ (nem lê o permissions.json)"
# shellcheck disable=SC2016
assert_eq "4" "$(printf '%s\n' 'source "$SCRIPT_DIR/../lib/claude/claude.sh"' '  claude_settings_load NICK_CLAUDE_SETTINGS || exit 1' '  notice="$(claude_permission_notice)"' '  claude_conversation_file "$a" "$b" "$1" file' | grep -cE "$claude_lib_pattern" || true)" "controle positivo: o filtro acha o source da lib/claude/ e as chamadas das funções dela"
for claude_op in settings permission-notice conversation-file conversation-latest conversation-cwd; do
  assert_contains "$launcher_code" "__bridge claude $claude_op" "o launcher chama a ponte: __bridge claude $claude_op"
done
# NS-80: a jail é do binário (nick/src/jail/). O launcher não carrega a lib/jail/, não chama nem
# define função jail_* (as globais JAIL_*/AGENT_JAIL_* são maiúsculas e não casam) e não escreve
# opção do ai-jail: as opções vêm só da ponte. A única exceção é o --no-save-config da linha exata
# da defesa das opções, no exec_claude.
jail_lib_pattern='lib/jail|jail\.sh|(^|[^A-Za-z0-9_])jail_[a-z_]+'
assert_eq "" "$(printf '%s\n' "$launcher_code" | grep -nE "$jail_lib_pattern" || true)" "o launcher não carrega a lib/jail/ nem chama ou define função jail_*"
# shellcheck disable=SC2016
assert_eq "4" "$(printf '%s\n' 'source "$SCRIPT_DIR/../lib/jail/jail.sh"' '  jail_check "$JAIL_ENABLED" x' '  mapfile -t options < <(jail_options a b c)' 'jail_status() {' '  show_jail_status' 'AGENT_JAIL_HOSTS="$JAIL_ALLOW_HOSTS"' '  x --jail-requirements' | grep -cE "$jail_lib_pattern" || true)" \
  "controle positivo: o filtro acha o source da lib/jail/ e as funções jail_* (e não o show_jail_status, as globais JAIL_* nem o --jail-requirements)"
jail_option_pattern='(^|[^A-Za-z0-9_-])--(no-save-config|no-status-bar|clean|agent-state|toolchains|no-github|no-ssh|no-aws|no-kube|no-gcloud|no-docker-config|no-docker|no-inherit-env|allow-host|forward-port|map|env|terminal-passthrough|bootstrap|init|rw-map|overlay-map|network|no-private-home|exec|github|ssh|aws|kube|gcloud|docker-config|docker|inherit-env|no-agent-state|no-network)([^A-Za-z0-9_-]|$)'
# shellcheck disable=SC2016
jail_defense_line='    if [ "${#options[@]}" -eq 0 ] || [ "${options[0]}" != "--no-save-config" ]; then'
assert_eq "1" "$(printf '%s\n' "$launcher_code" | grep -cxF -- "$jail_defense_line" || true)" "guarda: a linha exata da defesa das opções está no launcher"
assert_eq "" "$(printf '%s\n' "$launcher_code" | grep -vxF -- "$jail_defense_line" | grep -nE -- "$jail_option_pattern" || true)" "o launcher não escreve opção do ai-jail (só a ponte as monta), fora o --no-save-config da defesa"
# shellcheck disable=SC2016
assert_eq "5" "$(printf '%s\n' "$jail_defense_line" '    exec ai-jail --allow-host x "${options[@]}" -- claude' '  options+=(--map "$HOME/.cargo")' '  options+=(--github)' '  x --no-network' '  y --forward-port=5432' '  z --no-jail --jail-requirements' '  w --mapx --no-githubx' | grep -vxF -- "$jail_defense_line" | grep -cE -- "$jail_option_pattern" || true)" \
  "controle positivo: o filtro acha opções do ai-jail inteiras (e não o --no-jail, o --jail-requirements nem uma opção mais longa), e ignora só a linha exata da defesa"
for jail_op in mcp-hosts check status notice options requirements; do
  assert_contains "$launcher_code" "__bridge jail $jail_op " "o launcher chama a ponte: __bridge jail $jail_op"
done
# Os tipos do launcher são os 8 do menu de antes (com tudo ligado), na mesma ordem: a lista
# literal, que antes era conferida contra o menu do script removido no NS-75.
assert_eq "po po_discussion po_jira po_sentry tech_leader tech_leader_jira development review" "${ALL_TYPES[*]}" "guarda: os 8 tipos desta suíte são os de antes, na ordem (literal)"
assert_eq "$(printf '%s ' "${ALL_TYPES[@]}")" "$(sed -n 's/^AGENT_TYPES=(\(.*\))$/\1 /p' "$LAUNCHER")" "AGENT_TYPES do launcher são os 8 tipos, na ordem"
assert_not_exists "$ROOT_DIR/auto_scrum/logs" "no fim da suíte, não existe a pasta auto_scrum/logs/ (NS-75: o prompt não tem pasta de logs padrão)"
echo
echo "== shellcheck -x no launcher, nesta suíte e nos falsos =="
if command -v shellcheck > /dev/null 2>&1; then
  for checked in "$LAUNCHER" "$SCRIPT_DIR/test_nick_agent.sh" "$FIXTURES_BIN/ai-jail" "$FIXTURES_BIN/claude"; do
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

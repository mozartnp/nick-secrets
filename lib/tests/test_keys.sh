#!/usr/bin/env bash
#
# test_keys: testes em bash puro (sem framework) de lib/config/keys.sh, o registro de todas as
# chaves da configuração do nick (config_register_nick_keys). Cada caso roda num bash -c
# separado, que dá source em lib/config/config.sh e lib/config/keys.sh, nessa ordem. A
# biblioteca genérica (lib/config/config.sh) é testada só com chaves de mentira em
# lib/tests/test_config.sh; as chaves concretas são testadas aqui.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CONFIG_SH="$SCRIPT_DIR/../config/config.sh"
KEYS_SH="$SCRIPT_DIR/../config/keys.sh"

failures=0

# Diretório-base temporário único da suíte: cada teste usa um subdiretório dele, e nada é
# escrito dentro do repositório.
TEST_TMP="$(mktemp -d)"
trap 'rm -rf "$TEST_TMP"' EXIT

# shellcheck source=SCRIPTDIR/assert.sh
source "$SCRIPT_DIR/assert.sh"

# code_lines <file>: imprime as linhas de <file> que não são comentário de linha inteira.
code_lines() {
  grep -vE '^[[:space:]]*#' "$1" || true
}

# LOADER_SH: carrega as duas partes da biblioteca e registra as chaves do nick, como fazem as
# ferramentas (bin/nick-agent, bin/nick-init).
LOADER_SH="$TEST_TMP/loader.sh"
cat > "$LOADER_SH" <<EOF
source '$CONFIG_SH'
source '$KEYS_SH'
config_register_nick_keys
EOF

# run_keys <commands>: num bash separado, com set -euo pipefail, dá source em LOADER_SH e roda
# <commands>. O '|| true' mantém a suíte rodando (e reportando FAIL) mesmo se o bash de dentro
# morrer, ex: função ainda inexistente.
run_keys() {
  timeout 2 bash -c "set -euo pipefail; source '$LOADER_SH'; $1" 2>/dev/null || true
}

# run_loader <config_file> <out_prefix> [setup]: num bash separado, com as chaves do nick
# registradas, roda [setup] (padrão: nada), chama config_load <config_file> com stdout em
# <out_prefix>.out e stderr em <out_prefix>.err e imprime as 5 primeiras chaves separadas por
# '|' (chave não atribuída sai vazia).
run_loader() {
  local config_file="$1" out_prefix="$2" setup="${3:-:}"
  timeout 2 bash -c "source '$LOADER_SH'; $setup; config_load '$config_file' >'$out_prefix.out' 2>'$out_prefix.err'; printf '%s|%s|%s|%s|%s' \"\${STACK_DESCRIPTION-}\" \"\${SENTRY_ENABLED-}\" \"\${PERMISSION_ENABLED-}\" \"\${JIRA_ENABLED-}\" \"\${PRODUCTION_ENABLED-}\"" 2>/dev/null || true
}

# loaded_value <arquivo> <chave>: imprime o valor que config_load atribui a <chave>.
loaded_value() {
  local file="$1" key="$2"
  timeout 2 bash -c "source '$LOADER_SH'; config_load '$file' 2>/dev/null; loaded_key='$key'; printf '%s' \"\${!loaded_key-}\"" 2>/dev/null || true
}

# config_keys_blank [except_key]: imprime uma linha CHAVE="" pra cada chave registrada, menos
# <except_key>. Monta fixtures completas, que não disparam o aviso de chave ausente.
config_keys_blank() {
  local except_key="${1:-}"
  run_keys "for key in \"\${CONFIG_KEYS[@]}\"; do [ \"\$key\" = '$except_key' ] || printf '%s=\"\"\n' \"\$key\"; done"
}

# Nota de PRODUCTION_ENABLED: é uma das duas chaves com texto próprio nos avisos, porque o
# padrão desligado dela tira do prompt do PO uma pergunta que já existia.
production_note='a pergunta de impacto em produção está desligada no prompt do PO. Use "true" para ligá-la ou "false" para mantê-la desligada.'
# Nota de TDD_ENABLED: é a única flag ligada por padrão, então a nota diz que a TDD continua
# ligada (e não "a opção está desligada.").
tdd_note='a metodologia TDD continua ligada nos prompts de Tech Leader, Desenvolvimento e Review. Use "false" só em projeto sem testes automatizados.'
# Fim padrão do aviso de valor inválido, pra chave sem nota própria.
default_off_note="a opção está desligada."
# As notas como entram no aviso de chave ausente (a linha de comentário antes da chave).
production_note_line="# PRODUCTION_ENABLED: $production_note"
tdd_note_line="# TDD_ENABLED: $tdd_note"
# "Aviso de chave ausente" é o bloco do stderr cuja 1ª linha contém missing_marker.
missing_marker="não tem todas as chaves da configuração"

# missing_warning <file> [linha...]: imprime, sem \n final, o texto exato do aviso de chave
# ausente pra <file>, com uma linha "  <linha>" pra cada argumento.
missing_warning() {
  local file="$1" line
  shift
  printf '%s' "Aviso: $file não tem todas as chaves da configuração — cada chave ausente funciona como o valor sugerido abaixo. Adicione ao arquivo:"
  for line in "$@"; do
    printf '\n  %s' "$line"
  done
}

# value_warning <arquivo:linha> <chave> <valor> <fim>: imprime, sem \n final, o texto exato
# do aviso de valor inválido.
value_warning() {
  printf '%s' "Aviso: $1: valor \"$3\" inválido para $2 (valores aceitos: \"true\", \"false\" ou \"\") — $4"
}

# count_warnings <file>: imprime quantas linhas de <file> começam com "Aviso:".
count_warnings() {
  grep -c '^Aviso:' "$1" 2>/dev/null || true
}

# count_missing_warnings <file>: imprime quantos avisos de chave ausente há em <file> (nada, se
# o arquivo não existir).
count_missing_warnings() {
  grep -cF "$missing_marker" "$1" 2>/dev/null || true
}

# Variáveis que o próprio bash cria ou mexe entre os retratos (não são da biblioteca).
clean_bash_vars='_|BASH_.*|COLUMNS|LINES|FUNCNAME|LINENO|PIPESTATUS'

echo "== carga limpa: source de keys.sh só define config_register_nick_keys, sem registrar nada =="
clean_dir="$TEST_TMP/clean"
mkdir -p "$clean_dir"
clean_rc=0
# config.sh primeiro (keys.sh depende dela), e o retrato só em volta do source de keys.sh. Só
# redirecionamentos entre os retratos, pra o próprio teste não criar variável nenhuma.
timeout 2 bash --norc --noprofile -c "source '$CONFIG_SH'; compgen -v | sort > '$clean_dir/vars_before'; declare -F | sort > '$clean_dir/funcs_before'; source '$KEYS_SH' > '$clean_dir/out' 2>&1; compgen -v | sort > '$clean_dir/vars_after'; declare -F | sort > '$clean_dir/funcs_after'; printf '%s %s %s %s %s' \"\${#CONFIG_KEYS[@]}\" \"\${#CONFIG_KEY_DEFAULTS[@]}\" \"\${#CONFIG_KEY_NOTES[@]}\" \"\${#CONFIG_KEY_COMMENTS[@]}\" \"\${#CONFIG_KEY_PROMPTS[@]}\" > '$clean_dir/registry'" < /dev/null || clean_rc=$?
assert_eq "0" "$clean_rc" "source lib/config/keys.sh (depois de config.sh) num bash limpo termina com código 0"
assert_eq "" "$(cat "$clean_dir/out" 2>/dev/null || echo 'sem saída gravada')" "source lib/config/keys.sh não imprime nada (stdout nem stderr)"
clean_new_vars="$(comm -13 "$clean_dir/vars_before" "$clean_dir/vars_after" 2>/dev/null | grep -vxE "$clean_bash_vars" || true)"
clean_new_funcs="$(comm -13 "$clean_dir/funcs_before" "$clean_dir/funcs_after" 2>/dev/null | sed 's/^declare -f //' || true)"
assert_eq "" "$clean_new_vars" "source lib/config/keys.sh não cria nenhuma variável"
assert_eq "config_register_nick_keys" "$clean_new_funcs" "source lib/config/keys.sh só cria a função config_register_nick_keys"
assert_eq "0 0 0 0 0" "$(cat "$clean_dir/registry" 2>/dev/null || echo 'sem registro gravado')" "a carga de keys.sh não registra nada: os cinco arrays do registro continuam vazios"
# Num terminal com tamanho, o bash atualiza COLUMNS e LINES (checkwinsize) depois de cada comando
# externo: o mesmo retrato, num pseudo-terminal 80x24 (script, do util-linux), não pode mostrar
# nenhuma variável nova da biblioteca.
if script -qec true /dev/null > /dev/null 2>&1; then
  mkdir -p "$clean_dir/tty"
  script -qec "stty cols 80 rows 24; timeout 2 bash --norc --noprofile -c \"source '$CONFIG_SH'; compgen -v | sort > '$clean_dir/tty/vars_before'; source '$KEYS_SH' > '$clean_dir/tty/out' 2>&1; compgen -v | sort > '$clean_dir/tty/vars_after'\"" /dev/null < /dev/null > /dev/null 2>&1 || true
  clean_tty_new_vars="$(comm -13 "$clean_dir/tty/vars_before" "$clean_dir/tty/vars_after" 2>/dev/null | grep -vxE "$clean_bash_vars" || true)"
  assert_eq "true" "$([ -f "$clean_dir/tty/vars_after" ] && echo true || echo false)" "num terminal 80x24: o retrato foi gravado (amostra não vazia)"
  assert_eq "" "$clean_tty_new_vars" "num terminal 80x24: nenhuma variável nova (COLUMNS e LINES são do bash)"
  assert_eq "" "$(cat "$clean_dir/tty/out" 2>/dev/null || echo 'sem saída gravada')" "num terminal 80x24: source não imprime nada"
else
  echo "  PULADO: sem o script do util-linux pra simular um terminal"
fi

echo
echo "== carga limpa: estrutura do arquivo (sem shebang, sem bit de execução, sem set/exit/source/eval) =="
assert_eq "# shellcheck shell=bash" "$(head -n1 "$KEYS_SH" 2>/dev/null || true)" "a 1ª linha é a diretiva '# shellcheck shell=bash' (sem shebang)"
assert_eq "sem bit de execução" "$([ -e "$KEYS_SH" ] && [ ! -x "$KEYS_SH" ] && echo 'sem bit de execução' || echo 'executável ou inexistente')" "lib/config/keys.sh existe e não tem bit de execução"
keys_code="$(code_lines "$KEYS_SH" 2>/dev/null || true)"
assert_eq "" "$(grep -nE '(^|[;&|[:space:]])set[[:space:]]+[-+]' <<< "$keys_code" || true)" "nenhum set -e/set -o (nem outro set) fora de comentário"
assert_eq "" "$(grep -nwE 'exit|source|eval' <<< "$keys_code" || true)" "nenhum exit, source ou eval fora de comentário"
assert_eq "" "$(grep -nE '(^|[;&|])[[:space:]]*\.[[:space:]]+[^[:space:]]' <<< "$keys_code" || true)" "nenhum '. arquivo' fora de comentário"

echo
echo "== registro: config_register_nick_keys registra as chaves do nick, com os padrões e as notas de antes =="
nick_keys="STACK_DESCRIPTION SENTRY_ENABLED PERMISSION_ENABLED JIRA_ENABLED JIRA_URL PRODUCTION_ENABLED TDD_ENABLED JAIL_ENABLED JAIL_CLIPBOARD JAIL_FORWARD_PORTS JAIL_ALLOW_HOSTS"
assert_eq "$nick_keys" "$(run_keys "printf '%s' \"\${CONFIG_KEYS[*]}\"")" "CONFIG_KEYS é exatamente a lista de antes, na mesma ordem"
assert_eq "[][false][false][false][][false][true][false][][][]" "$(run_keys "printf '[%s]' \"\${CONFIG_KEY_DEFAULTS[@]}\"")" "os padrões de cada chave são os de antes, com JIRA_URL \"\" depois de JIRA_ENABLED (só TDD_ENABLED com \"true\")"
assert_eq "[][][][][][$production_note][$tdd_note][][][][]" "$(run_keys "printf '[%s]' \"\${CONFIG_KEY_NOTES[@]}\"")" "as notas são as de antes: só PRODUCTION_ENABLED e TDD_ENABLED têm nota (JIRA_URL sem nota)"
assert_eq "0" "$(run_keys "t_rc=0; config_register_nick_keys 2>/dev/null || t_rc=\$?; [ \"\$t_rc\" -ne 0 ] && printf 0 || printf 1")" "chamar config_register_nick_keys duas vezes retorna ≠ 0 (as chaves já foram registradas)"
assert_eq "1|11|depois" "$(timeout 2 bash -c "source '$LOADER_SH'; config_register_nick_keys 2>/dev/null; t_rc=\$?; printf '%s|%s|depois' \"\$t_rc\" \"\${#CONFIG_KEYS[@]}\"" 2>/dev/null || true)" "duas vezes, sem set -e: retorna 1, sem exit (o shell segue) e sem registrar de novo"
# Uma chamada que falha no meio para o registro ali (|| return 1): as chaves depois dela não
# entram. A JAIL_ENABLED readonly faz a sétima chamada falhar.
assert_eq "1|STACK_DESCRIPTION SENTRY_ENABLED PERMISSION_ENABLED JIRA_ENABLED JIRA_URL PRODUCTION_ENABLED TDD_ENABLED|depois" "$(timeout 2 bash -c "source '$CONFIG_SH'; source '$KEYS_SH'; readonly JAIL_ENABLED=x; config_register_nick_keys 2>/dev/null; t_rc=\$?; printf '%s|%s|depois' \"\$t_rc\" \"\${CONFIG_KEYS[*]}\"" 2>/dev/null || true)" "registro que falha no meio: retorna 1 sem exit e não registra as chaves seguintes"
assert_eq "parou" "$(timeout 2 bash -c "set -e; source '$CONFIG_SH'; source '$KEYS_SH'; readonly JAIL_ENABLED=x; trap 'printf parou' EXIT; config_register_nick_keys 2>/dev/null; trap - EXIT; printf seguiu" 2>/dev/null || true)" "registro que falha no meio, sob set -e: o chamador para na chamada (como o bloco de antes)"

echo
echo "== registro: o esqueleto (corpo) é idêntico byte a byte ao de antes do ticket NS-30 =="
skel_dir="$TEST_TMP/skeleton"
mkdir -p "$skel_dir"
run_keys "config_print_skeleton nick > '$skel_dir/skeleton.conf'" >/dev/null
# O corpo do esqueleto (tudo menos as três linhas de cabeçalho), fixado à mão: os comentários
# de cada chave, byte a byte, como eram registrados no topo do antigo script de linha de comando
# do auto_scrum (removido no NS-75), com os textos da jail atualizados no NS-75.
cat > "$skel_dir/body_expected.conf" <<'EOF'
# STACK_DESCRIPTION: stack técnica usada no prompt do Tech Leader/Desenvolvimento
# (texto livre, sem ponto final no fim — o template já adiciona).
# Exemplo: STACK_DESCRIPTION="Django avançado, django-tenants, Django ORM, PostgreSQL, pytest e TDD"
STACK_DESCRIPTION=""
# SENTRY_ENABLED: "true" se esse projeto usa Sentry — a opção "PO - Criar ticket a partir
# do Sentry" aparece no menu principal (o PO busca o issue pelo MCP do Sentry do .mcp.json
# do projeto alvo), e os prompts de PO e Tech Leader passam a mencionar links de erro
# externo. Padrão é opt-in: vazio ou "false" esconde a opção e tira a menção dos prompts.
SENTRY_ENABLED="false"
# PERMISSION_ENABLED: "true" se esse projeto tem um sistema de permissões — o PO passa a
# avaliar, pra cada pedido, se será necessário adicionar uma nova permissão. Padrão é
# opt-in: vazio ou "false" tira essa pergunta do prompt do PO.
PERMISSION_ENABLED="false"
# JIRA_ENABLED: "true" se esse projeto tem o MCP do Jira configurado (.mcp.json do
# projeto alvo) — só então a opção "PO - Criar ticket a partir do Jira" aparece no menu
# principal. Padrão é opt-in: vazio ou "false" esconde a opção do menu.
JIRA_ENABLED="false"
# JIRA_URL: base dos links do Jira (ex: https://empresa.atlassian.net/jira/browse/). O nick
# monta o link de cada ticket e épico com ID do Jira como base + ID e o mostra no painel e
# nos formulários das etapas. Guardada exatamente como digitada. Vazio: sem link.
JIRA_URL=""
# PRODUCTION_ENABLED: "true" se esse projeto já está em produção — o PO passa a avaliar,
# pra cada pedido, se existe impacto em produção. Padrão é opt-in: vazio ou "false" tira
# essa pergunta do prompt do PO. Ligue ("true") quando o projeto entrar em produção.
PRODUCTION_ENABLED="false"
# TDD_ENABLED: "true" mantém a metodologia TDD nos prompts de Tech Leader, Desenvolvimento
# e Review. Use "false" só em projeto sem testes automatizados (ex: site em HTML estático):
# o plano passa a dizer como cada critério de aceite será verificado, e a suíte só roda se
# existir. Ao contrário das outras chaves *_ENABLED, vazio ou valor inválido mantêm a TDD
# ligada — só "false" desliga.
TDD_ENABLED="true"
# JAIL_ENABLED: "true" roda o claude de todas as etapas dentro do sandbox ai-jail: escrita
# só no diretório do projeto, o resto do sistema somente leitura e ~/.ssh, ~/.gnupg, ~/.aws
# e dados de navegador escondidos. Precisa do ai-jail e, no Linux, do bubblewrap (bwrap),
# instalados por você — veja a seção "Requisitos da jail (opcional)" do INSTALL.md (o nick
# avisa ao abrir se falta algo) e a seção "Sandbox (ai-jail)" do README. Se ligada e a jail
# não funcionar nesta máquina, o nick não abre o agente e mostra o erro. A rede da jail é
# filtrada, e ela libera os MCPs remotos: mcp.atlassian.com quando JIRA_ENABLED="true" e
# mcp.sentry.dev quando SENTRY_ENABLED="true". Padrão é opt-in: vazio ou "false" roda o
# claude direto, como antes.
JAIL_ENABLED="false"
# JAIL_CLIPBOARD: só vale com JAIL_ENABLED="true". Quanto do terminal e do clipboard a jail
# libera; o nick mostra o nível a cada execução:
#   "restrito": não dá pra copiar de dentro do claude;
#   "medio" (ou vazio, o padrão): copia (--terminal-passthrough do ai-jail), mas o agente
#   pode escrever no seu clipboard e mandar sequências de controle ao terminal;
#   "brando": copia e o Ctrl+V do claude cola (--terminal-passthrough --display), mas o
#   agente pode LER o seu clipboard (senhas, tokens) e abrir janelas na sua tela.
# Nos três, cole com o botão direito → Colar. Outro valor faz o nick recusar o agente com erro.
# Veja a seção "Sandbox (ai-jail)" do README.
JAIL_CLIPBOARD=""
# JAIL_FORWARD_PORTS: só vale com JAIL_ENABLED="true". Portas de localhost da sua máquina
# que o claude alcança de dentro da jail (--forward-port do ai-jail), separadas por espaço —
# ex: o PostgreSQL do Docker que os testes usam. Exemplo:
#   JAIL_FORWARD_PORTS="54320 6379"
# Cada porta liberada dá ao agente acesso total ao serviço dela. Este arquivo é commitado
# com o projeto, então o time inteiro herda a lista. Vazio: nenhuma porta (o localhost da
# máquina fica inalcançável). Outro formato faz o nick recusar o agente com erro. Veja a seção
# "Sandbox (ai-jail)" do README.
JAIL_FORWARD_PORTS=""
# JAIL_ALLOW_HOSTS: só vale com JAIL_ENABLED="true". Hosts que o claude alcança de dentro
# da jail (--allow-host do ai-jail), separados por espaço — ex: a documentação da stack do
# projeto. Exemplo:
#   JAIL_ALLOW_HOSTS="docs.djangoproject.com tailwindcss.com"
# Cada host libera também os subdomínios dele. Já são liberados os hosts dos MCPs ligados
# acima e os da lista padrão do nick (lib/jail/allow_hosts.txt, com a documentação do
# Claude, de Python, Django etc.). Este arquivo é commitado com o projeto, então o time
# inteiro herda a lista. Vazio: nenhum host além desses. Outro formato (com https://, porta
# ou caminho) faz o nick recusar o agente com erro. Veja a seção "Sandbox (ai-jail)" do README.
JAIL_ALLOW_HOSTS=""
EOF
tail -n +4 "$skel_dir/skeleton.conf" > "$skel_dir/body.conf" 2>/dev/null || true
assert_eq "igual" "$(cmp -s "$skel_dir/body_expected.conf" "$skel_dir/body.conf" && echo igual || echo diferente)" "o corpo do esqueleto (sem as 3 linhas de cabeçalho) é idêntico byte a byte ao de antes, com a JIRA_URL do NS-53"
assert_eq "3" "$(grep -c '^# .*nick' <(head -n3 "$skel_dir/skeleton.conf" 2>/dev/null) || true)" "as 3 linhas de cabeçalho citam o nome passado a config_print_skeleton (nick)"

echo
echo "== registro: as chamadas ficam num bloco contíguo, dentro de config_register_nick_keys =="
# register_block_problems <arquivo> <chaves>: imprime um problema por linha (nada, se o
# registro de <arquivo> está certo), comparando com <chaves> (uma por linha, na ordem de
# CONFIG_KEYS). Não recorta o bloco por linha em branco: o comentário de uma chave pode ter
# linha vazia (o esqueleto a escreve como "#"). Usa os números de linha das próprias chamadas
# "config_register_key":
#   - há uma chamada por chave fora de comentário, e nenhuma outra;
#   - os nomes saem na ordem de <chaves>;
#   - toda chamada fica dentro do corpo de config_register_nick_keys() (da linha da
#     definição até o primeiro "}" na coluna 0 depois dela);
#   - entre a primeira e a última chamada não há definição de função nem atribuição CHAVE=.
register_block_problems() {
  local file="$1" expected_keys="$2" code calls first last start end
  code="$(grep -vE '^[[:space:]]*#' "$file" || true)"
  calls="$(grep -nE '^[[:space:]]*config_register_key [A-Z0-9_]+' "$file" || true)"
  if [ "$(grep -cw 'config_register_key' <<< "$code" || true)" != "$(grep -c . <<< "$expected_keys" || true)" ]; then
    echo "número de chamadas config_register_key diferente do número de chaves"
  fi
  if [ "$(sed -E 's/^[0-9]+:[[:space:]]*config_register_key ([A-Z0-9_]+).*/\1/' <<< "$calls")" != "$expected_keys" ]; then
    echo "nomes das chamadas fora da ordem de CONFIG_KEYS"
  fi
  first="$(head -n1 <<< "$calls" | cut -d: -f1)"
  last="$(tail -n1 <<< "$calls" | cut -d: -f1)"
  start="$(grep -nE '^config_register_nick_keys\(\) \{' "$file" | head -n1 | cut -d: -f1 || true)"
  if [ -z "$first" ] || [ -z "$start" ]; then
    echo "sem chamada de registro ou sem config_register_nick_keys() no arquivo"
    return 0
  fi
  end="$(awk -v start="$start" 'NR > start && /^\}/{print NR; exit}' "$file")"
  if [ -z "$end" ] || [ "$first" -le "$start" ] || [ "$last" -ge "$end" ]; then
    echo "chamada de registro fora de config_register_nick_keys()"
  fi
  if sed -n "${first},${last}p" "$file" | grep -qE '^([a-z_]+\(\)|[A-Z_]+=)'; then
    echo "código entre a primeira e a última chamada de registro"
  fi
}
registered_keys="$(run_keys "printf '%s\n' \"\${CONFIG_KEYS[@]}\"")"
assert_eq "true" "$([ -n "$registered_keys" ] && echo true || echo false)" "o registro tem pelo menos uma chave (amostra não vazia)"
assert_eq "" "$(register_block_problems "$KEYS_SH" "$registered_keys")" "o bloco de registro é contíguo, dentro de config_register_nick_keys, com uma chamada por chave na ordem de CONFIG_KEYS e nenhuma fora dele"
register_dir="$TEST_TMP/register_block"
mkdir -p "$register_dir"
# Regressão: linha vazia dentro do comentário da primeira chave (depois da 1ª linha do
# comentário) não quebra a checagem.
awk '{print} /config_register_key [A-Z]/{found++} found == 1 && !done && !/config_register_key [A-Z]/{print ""; done=1}' "$KEYS_SH" > "$register_dir/blank_comment_line.sh"
assert_eq "1" "$(diff "$KEYS_SH" "$register_dir/blank_comment_line.sh" | grep -c '^> $' || true)" "cópia de regressão: tem uma linha vazia a mais, dentro do bloco de registro"
assert_eq "" "$(register_block_problems "$register_dir/blank_comment_line.sh" "$registered_keys")" "linha vazia no comentário de uma chave: o bloco de registro continua válido"
# Controles negativos: uma chamada a mais no fim do arquivo (fora da função) e um registro no
# corpo do arquivo são pegos.
{ cat "$KEYS_SH"; printf '%s\n' "config_register_key LATE_ENABLED \"false\" \"\" 'LATE_ENABLED: tarde.'"; } > "$register_dir/late_key.sh"
assert_contains "$(register_block_problems "$register_dir/late_key.sh" "$registered_keys")" "número de chamadas config_register_key diferente do número de chaves" "chave registrada no fim do arquivo: a checagem acusa a chamada a mais"
sed -E 's/^config_register_nick_keys\(\) \{$/config_register_nick_keys_old() {/' "$KEYS_SH" > "$register_dir/no_function.sh"
assert_contains "$(register_block_problems "$register_dir/no_function.sh" "$registered_keys")" "sem chamada de registro ou sem config_register_nick_keys() no arquivo" "sem config_register_nick_keys(): a checagem acusa"

echo
echo "== esqueleto: amigável a lint/pre-commit e consistente com config_load =="
skel_file="$skel_dir/skeleton.conf"
skel_first_line="$(head -n1 "$skel_file" 2>/dev/null || true)"
assert_eq "sem shebang" "$(case "$skel_first_line" in '#!'*) echo 'com shebang' ;; *) echo 'sem shebang' ;; esac)" "esqueleto não começa com shebang"
assert_eq "0" "$(grep -c '[[:space:]]$' "$skel_file" 2>/dev/null || true)" "esqueleto não tem espaço (nem \\r) no fim de nenhuma linha"
assert_eq '\n' "$(tail -c1 "$skel_file" 2>/dev/null | od -An -c | tr -d ' ')" "esqueleto termina com \\n"

skeleton_result="$(run_loader "$skel_file" "$skel_dir/skeleton_loader" "STACK_DESCRIPTION=antes")"
assert_eq "|false|false|false|false" "$skeleton_result" "esqueleto carregado pelo leitor: flags false e STACK_DESCRIPTION vazio"
assert_eq "" "$(cat "$skel_dir/skeleton_loader.err" 2>/dev/null || echo 'sem stderr')" "esqueleto carregado pelo leitor não gera aviso (nem pelos comentários que citam CHAVE=\"valor\")"
assert_eq "true" "$(loaded_value "$skel_file" TDD_ENABLED)" "esqueleto carregado pelo leitor: TDD_ENABLED vem \"true\""

skeleton_keys="$(grep -oE '^[A-Z_]+=' "$skel_file" 2>/dev/null | tr -d '=' | sort || true)"
assert_eq "$(sort <<< "$registered_keys")" "$skeleton_keys" "chaves atribuídas no esqueleto são exatamente as de CONFIG_KEYS"

# Testes-guarda da regra liga/desliga (config_is_toggle_key, em lib/config/config.sh): o
# esqueleto é o modelo, então toda chave com "false" ou "true" nele precisa passar pela
# checagem de valor, e toda chave com "" não. skeleton_toggle_lines guarda a linha inteira,
# com o padrão da chave.
skeleton_guard_dir="$skel_dir/guard"
mkdir -p "$skeleton_guard_dir"
skeleton_toggle_lines=()
skeleton_text_keys=()
skeleton_other_lines=""
while IFS= read -r skeleton_line; do
  skeleton_key="${skeleton_line%%=*}"
  if [ "$skeleton_line" = "$skeleton_key=\"false\"" ] || [ "$skeleton_line" = "$skeleton_key=\"true\"" ]; then
    skeleton_toggle_lines+=("$skeleton_line")
  elif [ "$skeleton_line" = "$skeleton_key=\"\"" ]; then
    skeleton_text_keys+=("$skeleton_key")
  else
    skeleton_other_lines+="$skeleton_line"$'\n'
  fi
done < <(grep -E '^[A-Z_]+=' "$skel_file" 2>/dev/null || true)
assert_eq "" "$skeleton_other_lines" "toda chave do esqueleto é liga/desliga (=\"false\"/=\"true\") ou texto (=\"\")"
assert_eq "true" "$([ "${#skeleton_toggle_lines[@]}" -gt 0 ] && [ "${#skeleton_text_keys[@]}" -gt 0 ] && echo true || echo false)" "o esqueleto tem pelo menos uma chave liga/desliga e uma de texto"

for skeleton_line in "${skeleton_toggle_lines[@]}"; do
  skeleton_key="${skeleton_line%%=*}"
  skeleton_copy="$skeleton_guard_dir/toggle_$skeleton_key.conf"
  sed "s/^$skeleton_line\$/$skeleton_key=\"sim\"/" "$skel_file" > "$skeleton_copy"
  run_loader "$skeleton_copy" "$skeleton_guard_dir/toggle_$skeleton_key" >/dev/null
  assert_eq "true" "$(grep -qxF "$skeleton_key=\"sim\"" "$skeleton_copy" && echo true || echo false)" "esqueleto com $skeleton_line trocado por $skeleton_key=\"sim\": a cópia tem a linha trocada"
  assert_eq "1" "$(count_warnings "$skeleton_guard_dir/toggle_$skeleton_key.err")" "esqueleto com $skeleton_key=\"sim\": exatamente um aviso (toda liga/desliga do modelo é checada)"
  assert_contains "$(cat "$skeleton_guard_dir/toggle_$skeleton_key.err" 2>/dev/null || true)" "valor \"sim\" inválido para $skeleton_key" "esqueleto com $skeleton_key=\"sim\": o aviso é o de valor inválido"
done

for skeleton_key in "${skeleton_text_keys[@]}"; do
  skeleton_copy="$skeleton_guard_dir/text_$skeleton_key.conf"
  sed "s/^$skeleton_key=\"\"\$/$skeleton_key=\"sim\"/" "$skel_file" > "$skeleton_copy"
  run_loader "$skeleton_copy" "$skeleton_guard_dir/text_$skeleton_key" >/dev/null
  assert_eq "true" "$(grep -qxF "$skeleton_key=\"sim\"" "$skeleton_copy" && echo true || echo false)" "esqueleto com $skeleton_key=\"sim\": a cópia tem a linha trocada"
  assert_eq "0" "$(count_warnings "$skeleton_guard_dir/text_$skeleton_key.err")" "esqueleto com $skeleton_key=\"sim\": nenhum aviso (chave de texto não é checada)"
done

# Linhas sugeridas pelo aviso de chave ausente, sem os dois espaços do começo.
: > "$skeleton_guard_dir/empty.conf"
run_loader "$skeleton_guard_dir/empty.conf" "$skeleton_guard_dir/empty" >/dev/null
skeleton_suggested_keys=""
skeleton_unmatched_lines=""
while IFS= read -r skeleton_line; do
  skeleton_line="${skeleton_line#  }"
  skeleton_suggested_keys+="${skeleton_line%%=*}"$'\n'
  if ! grep -qxF "$skeleton_line" "$skel_file"; then
    skeleton_unmatched_lines+="$skeleton_line"$'\n'
  fi
done <<< "$(grep -E '^  [A-Z_]+=' "$skeleton_guard_dir/empty.err" 2>/dev/null || true)"
assert_eq "" "$skeleton_unmatched_lines" "cada linha sugerida pelo aviso de chave ausente é idêntica à linha do esqueleto"
assert_eq "$registered_keys" "$(printf '%s' "$skeleton_suggested_keys")" "as chaves sugeridas pelo aviso de chave ausente são exatamente as de CONFIG_KEYS, na mesma ordem"

# Ida e volta: o bloco sugerido (o aviso menos a 1ª linha, inclusive as linhas de nota),
# colado como está num arquivo novo, carrega sem nenhum aviso.
tail -n +2 "$skeleton_guard_dir/empty.err" > "$skeleton_guard_dir/pasted.conf" 2>/dev/null || true
skeleton_pasted_result="$(run_loader "$skeleton_guard_dir/pasted.conf" "$skeleton_guard_dir/pasted" "STACK_DESCRIPTION=antes")"
assert_eq "|false|false|false|false" "$skeleton_pasted_result" "bloco do aviso de chave ausente colado num arquivo: as chaves carregam com o padrão do esqueleto"
assert_eq "" "$(cat "$skeleton_guard_dir/pasted.err" 2>/dev/null || echo 'sem stderr')" "bloco do aviso de chave ausente colado num arquivo: carrega sem nenhum aviso"

# Chave nova só no registro (config_register_key): entra nas duas checagens sem mudar a lógica.
skeleton_new_setup="config_register_key NEW_FLAG_ENABLED 'false' '' 'NEW_FLAG_ENABLED: flag nova.'; config_register_key NEW_TEXT '' '' 'NEW_TEXT: texto novo.'"
skeleton_new_file="$skeleton_guard_dir/new_keys.conf"
{ cat "$skel_file"; printf '%s\n' 'NEW_FLAG_ENABLED="sim"' 'NEW_TEXT="sim"'; } > "$skeleton_new_file"
skeleton_new_line="$(grep -nxF 'NEW_FLAG_ENABLED="sim"' "$skeleton_new_file" | cut -d: -f1)"
run_loader "$skeleton_new_file" "$skeleton_guard_dir/new_keys" "$skeleton_new_setup" >/dev/null
assert_eq "1" "$(count_warnings "$skeleton_guard_dir/new_keys.err")" "chaves novas NEW_FLAG_ENABLED/NEW_TEXT com \"sim\": exatamente um aviso"
assert_eq "$(value_warning "$skeleton_new_file:$skeleton_new_line" NEW_FLAG_ENABLED sim "$default_off_note")" "$(cat "$skeleton_guard_dir/new_keys.err" 2>/dev/null || true)" "chaves novas com \"sim\": só NEW_FLAG_ENABLED recebe o aviso de valor"

run_loader "$skel_file" "$skeleton_guard_dir/new_keys_missing" "$skeleton_new_setup" >/dev/null
assert_eq "1" "$(count_warnings "$skeleton_guard_dir/new_keys_missing.err")" "chaves novas ausentes do esqueleto: exatamente um aviso"
assert_eq "$(missing_warning "$skel_file" 'NEW_FLAG_ENABLED="false"' 'NEW_TEXT=""')" "$(cat "$skeleton_guard_dir/new_keys_missing.err" 2>/dev/null || true)" "chaves novas ausentes do esqueleto: o aviso de chave ausente lista as duas, com o padrão de cada tipo"

config_keys_blank > "$skeleton_guard_dir/blank.conf"
run_loader "$skeleton_guard_dir/blank.conf" "$skeleton_guard_dir/blank" >/dev/null
assert_eq "" "$(cat "$skeleton_guard_dir/blank.err" 2>/dev/null || echo 'sem stderr')" "config_keys_blank monta uma fixture completa: carrega sem nenhum aviso"

echo
echo "== JAIL_ENABLED: registrada na quarta posição a partir do fim, padrão \"false\", com comentário no esqueleto =="
jail_skeleton="$(cat "$skel_file" 2>/dev/null || true)"
assert_eq "JAIL_ENABLED"$'\n'"JAIL_CLIPBOARD"$'\n'"JAIL_FORWARD_PORTS"$'\n'"JAIL_ALLOW_HOSTS" "$(tail -n4 <<< "$registered_keys")" "JAIL_ENABLED, JAIL_CLIPBOARD, JAIL_FORWARD_PORTS e JAIL_ALLOW_HOSTS são as quatro últimas chaves de CONFIG_KEYS"
assert_contains "$jail_skeleton" 'JAIL_ENABLED="false"' "o esqueleto tem JAIL_ENABLED=\"false\""
jail_skeleton_comment="$(awk '/^# JAIL_ENABLED:/{found=1} /^JAIL_ENABLED=/{found=0} found' <<< "$jail_skeleton")"
for jail_word in ai-jail bubblewrap README INSTALL.md JIRA_ENABLED SENTRY_ENABLED mcp.atlassian.com mcp.sentry.dev; do
  assert_contains "$jail_skeleton_comment" "$jail_word" "o comentário de JAIL_ENABLED no esqueleto cita $jail_word"
done
# NS-75: o texto diz o que o nick faz com a jail quebrada (as citações ao script removido são
# cobertas pela guarda tests/test_legacy_refs.sh, que varre o lib/config/keys.sh).
assert_not_contains "$jail_skeleton" "auto_scrum para" "o esqueleto não diz que o auto_scrum para"
assert_contains "$jail_skeleton_comment" "o nick não abre o agente e mostra o erro" "o comentário de JAIL_ENABLED diz o que o nick faz com a jail quebrada"
assert_eq "" "$(run_keys "config_key_note JAIL_ENABLED")" "JAIL_ENABLED não tem nota (o aviso de valor termina em \"a opção está desligada.\")"
jail_reg_dir="$TEST_TMP/jail_register"
mkdir -p "$jail_reg_dir"
printf '%s\n' "$(config_keys_blank JAIL_ENABLED)" 'JAIL_ENABLED="sim"' > "$jail_reg_dir/invalid.conf"
run_loader "$jail_reg_dir/invalid.conf" "$jail_reg_dir/invalid" >/dev/null
assert_eq "$(value_warning "$jail_reg_dir/invalid.conf:$(wc -l < "$jail_reg_dir/invalid.conf")" JAIL_ENABLED sim "$default_off_note")" "$(cat "$jail_reg_dir/invalid.err" 2>/dev/null || true)" "JAIL_ENABLED=\"sim\": aviso de valor, terminando em \"a opção está desligada.\""
config_keys_blank JAIL_ENABLED > "$jail_reg_dir/missing.conf"
run_loader "$jail_reg_dir/missing.conf" "$jail_reg_dir/missing" >/dev/null
assert_eq "$(missing_warning "$jail_reg_dir/missing.conf" 'JAIL_ENABLED="false"')" "$(cat "$jail_reg_dir/missing.err" 2>/dev/null || true)" "sem a linha JAIL_ENABLED: aviso de chave ausente sugerindo JAIL_ENABLED=\"false\""

echo
echo "== JAIL_CLIPBOARD: registrada na penúltima posição, chave de texto (padrão \"\"), sem nota, com comentário no esqueleto =="
assert_contains "$jail_skeleton" 'JAIL_CLIPBOARD=""' "o esqueleto tem JAIL_CLIPBOARD=\"\""
clip_skeleton_comment="$(awk '/^# JAIL_CLIPBOARD:/{found=1} /^JAIL_CLIPBOARD=/{found=0} found' <<< "$jail_skeleton")"
for clip_word in 'JAIL_ENABLED="true"' '"restrito"' '"medio"' '"brando"' --terminal-passthrough --display clipboard 'botão direito → Colar' Ctrl+V README; do
  assert_contains "$clip_skeleton_comment" "$clip_word" "o comentário de JAIL_CLIPBOARD no esqueleto cita $clip_word"
done
# Shift+Insert no terminal do VS Code (Linux) cola a seleção primária, não o clipboard.
assert_not_contains "$clip_skeleton_comment" "Shift+Insert" "o comentário de JAIL_CLIPBOARD não manda colar com Shift+Insert"
# jail_print_status mostra só o nível; o risco fica no comentário e no README.
assert_not_contains "$clip_skeleton_comment" "e o risco" "o comentário de JAIL_CLIPBOARD não promete mostrar o risco a cada execução"
assert_contains "$clip_skeleton_comment" "mostra o nível a cada execução" "o comentário de JAIL_CLIPBOARD diz que o nick mostra o nível a cada execução"
assert_eq "" "$(run_keys "config_key_note JAIL_CLIPBOARD")" "JAIL_CLIPBOARD não tem nota"
# Chave de texto: a config.sh não valida o valor (quem valida é jail_check, com a jail ligada).
printf '%s\n' "$(config_keys_blank JAIL_CLIPBOARD)" 'JAIL_CLIPBOARD="total"' > "$jail_reg_dir/clip_invalid.conf"
run_loader "$jail_reg_dir/clip_invalid.conf" "$jail_reg_dir/clip_invalid" >/dev/null
assert_eq "" "$(cat "$jail_reg_dir/clip_invalid.err" 2>/dev/null || true)" "JAIL_CLIPBOARD=\"total\": a carga da configuração não avisa (a validação é da jail)"
config_keys_blank JAIL_CLIPBOARD > "$jail_reg_dir/clip_missing.conf"
run_loader "$jail_reg_dir/clip_missing.conf" "$jail_reg_dir/clip_missing" >/dev/null
assert_eq "$(missing_warning "$jail_reg_dir/clip_missing.conf" 'JAIL_CLIPBOARD=""')" "$(cat "$jail_reg_dir/clip_missing.err" 2>/dev/null || true)" "sem a linha JAIL_CLIPBOARD: aviso de chave ausente sugerindo JAIL_CLIPBOARD=\"\""

echo
echo "== JAIL_FORWARD_PORTS: chave de texto (padrão \"\"), sem nota, com comentário no esqueleto =="
assert_contains "$jail_skeleton" 'JAIL_FORWARD_PORTS=""' "o esqueleto tem JAIL_FORWARD_PORTS=\"\""
ports_skeleton_comment="$(awk '/^# JAIL_FORWARD_PORTS:/{found=1} /^JAIL_FORWARD_PORTS=/{found=0} found' <<< "$jail_skeleton")"
for ports_word in 'JAIL_ENABLED="true"' localhost --forward-port 'JAIL_FORWARD_PORTS="54320 6379"' "separadas por espaço" "commitado" README; do
  assert_contains "$ports_skeleton_comment" "$ports_word" "o comentário de JAIL_FORWARD_PORTS no esqueleto cita $ports_word"
done
assert_eq "" "$(run_keys "config_key_note JAIL_FORWARD_PORTS")" "JAIL_FORWARD_PORTS não tem nota"
printf '%s\n' "$(config_keys_blank JAIL_FORWARD_PORTS)" 'JAIL_FORWARD_PORTS="abc"' > "$jail_reg_dir/ports_invalid.conf"
run_loader "$jail_reg_dir/ports_invalid.conf" "$jail_reg_dir/ports_invalid" >/dev/null
assert_eq "" "$(cat "$jail_reg_dir/ports_invalid.err" 2>/dev/null || true)" "JAIL_FORWARD_PORTS=\"abc\": a carga da configuração não avisa (a validação é da jail)"
config_keys_blank JAIL_FORWARD_PORTS > "$jail_reg_dir/ports_missing.conf"
run_loader "$jail_reg_dir/ports_missing.conf" "$jail_reg_dir/ports_missing" >/dev/null
assert_eq "$(missing_warning "$jail_reg_dir/ports_missing.conf" 'JAIL_FORWARD_PORTS=""')" "$(cat "$jail_reg_dir/ports_missing.err" 2>/dev/null || true)" "sem a linha JAIL_FORWARD_PORTS: aviso de chave ausente sugerindo JAIL_FORWARD_PORTS=\"\""

echo
echo "== JAIL_ALLOW_HOSTS: registrada por último, chave de texto (padrão \"\"), sem nota, com comentário no esqueleto =="
assert_eq 'JAIL_ALLOW_HOSTS=""' "$(tail -n1 <<< "$jail_skeleton")" "o esqueleto termina com JAIL_ALLOW_HOSTS=\"\""
hosts_skeleton_comment="$(awk '/^# JAIL_ALLOW_HOSTS:/{found=1} /^JAIL_ALLOW_HOSTS=/{found=0} found' <<< "$jail_skeleton")"
for hosts_word in 'JAIL_ENABLED="true"' --allow-host 'JAIL_ALLOW_HOSTS="docs.djangoproject.com tailwindcss.com"' "separados por espaço" "subdomínios" "lista padrão do nick" "lib/jail/allow_hosts.txt" "commitado" README; do
  assert_contains "$hosts_skeleton_comment" "$hosts_word" "o comentário de JAIL_ALLOW_HOSTS no esqueleto cita $hosts_word"
done
assert_eq "" "$(run_keys "config_key_note JAIL_ALLOW_HOSTS")" "JAIL_ALLOW_HOSTS não tem nota"
printf '%s\n' "$(config_keys_blank JAIL_ALLOW_HOSTS)" 'JAIL_ALLOW_HOSTS="https://x"' > "$jail_reg_dir/hosts_invalid.conf"
run_loader "$jail_reg_dir/hosts_invalid.conf" "$jail_reg_dir/hosts_invalid" >/dev/null
assert_eq "" "$(cat "$jail_reg_dir/hosts_invalid.err" 2>/dev/null || true)" "JAIL_ALLOW_HOSTS=\"https://x\": a carga da configuração não avisa (a validação é da jail)"
config_keys_blank JAIL_ALLOW_HOSTS > "$jail_reg_dir/hosts_missing.conf"
run_loader "$jail_reg_dir/hosts_missing.conf" "$jail_reg_dir/hosts_missing" >/dev/null
assert_eq "$(missing_warning "$jail_reg_dir/hosts_missing.conf" 'JAIL_ALLOW_HOSTS=""')" "$(cat "$jail_reg_dir/hosts_missing.err" 2>/dev/null || true)" "sem a linha JAIL_ALLOW_HOSTS: aviso de chave ausente sugerindo JAIL_ALLOW_HOSTS=\"\""

echo
echo "== JIRA_URL (NS-53): chave de texto logo depois de JIRA_ENABLED, a única com pergunta do init =="
jira_url_prompt='URL base dos links do Jira (opcional, Enter para pular; ex: https://empresa.atlassian.net/jira/browse/): '
assert_eq "JIRA_ENABLED JIRA_URL" "$(grep -oE '^(JIRA_ENABLED|JIRA_URL)$' <<< "$registered_keys" | paste -sd ' ' -)" "JIRA_URL vem logo depois de JIRA_ENABLED em CONFIG_KEYS"
assert_eq "$(($(grep -nx JIRA_ENABLED <<< "$registered_keys" | cut -d: -f1) + 1))" "$(grep -nx JIRA_URL <<< "$registered_keys" | cut -d: -f1)" "JIRA_URL está na posição seguinte à de JIRA_ENABLED"
assert_eq "JIRA_URL|$jira_url_prompt" "$(run_keys "for i in \"\${!CONFIG_KEYS[@]}\"; do [ -z \"\${CONFIG_KEY_PROMPTS[\$i]}\" ] || printf '%s|%s\n' \"\${CONFIG_KEYS[\$i]}\" \"\${CONFIG_KEY_PROMPTS[\$i]}\"; done")" "JIRA_URL é a única chave com pergunta do init, com o texto fixado"
assert_eq "" "$(run_keys "config_key_note JIRA_URL")" "JIRA_URL não tem nota"
assert_contains "$jail_skeleton" 'JIRA_URL=""' "o esqueleto tem JIRA_URL=\"\""
printf '%s\n' "$(config_keys_blank JIRA_URL)" 'JIRA_URL="qualquer coisa, sem validar"' > "$jail_reg_dir/jira_url_any.conf"
run_loader "$jail_reg_dir/jira_url_any.conf" "$jail_reg_dir/jira_url_any" >/dev/null
assert_eq "" "$(cat "$jail_reg_dir/jira_url_any.err" 2>/dev/null || true)" "JIRA_URL com qualquer texto: a carga não avisa (o formato não é validado)"
assert_eq "qualquer coisa, sem validar" "$(loaded_value "$jail_reg_dir/jira_url_any.conf" JIRA_URL)" "JIRA_URL é lida literalmente"
config_keys_blank JIRA_URL > "$jail_reg_dir/jira_url_missing.conf"
run_loader "$jail_reg_dir/jira_url_missing.conf" "$jail_reg_dir/jira_url_missing" >/dev/null
assert_eq "$(missing_warning "$jail_reg_dir/jira_url_missing.conf" 'JIRA_URL=""')" "$(cat "$jail_reg_dir/jira_url_missing.err" 2>/dev/null || true)" "sem a linha JIRA_URL: aviso de chave ausente sugerindo JIRA_URL=\"\""

echo
echo "== nenhuma chave de configuração nova: CONFIG_KEYS igual à de antes do ticket 21 =="
assert_eq "$nick_keys" "$(run_keys "printf '%s' \"\${CONFIG_KEYS[*]}\"")" "CONFIG_KEYS não ganhou chave além da JIRA_URL do NS-53 (as regras do claude não têm flag para desligar)"

echo
echo '== config_load (migrado da suíte do antigo script do auto_scrum, NS-75): lê só CHAVE="valor" das chaves conhecidas, sem executar nada =='
lpc_dir="$TEST_TMP/load_project_config"
mkdir -p "$lpc_dir"

printf '%s\n' \
  "$(config_keys_blank)" \
  '# Config de exemplo, no formato do esqueleto.' \
  '# Exemplo: STACK_DESCRIPTION="não deve ser lido"' \
  'STACK_DESCRIPTION="Bash (POSIX [ ], set -euo pipefail), pytest e TDD"' \
  '' \
  'SENTRY_ENABLED="true"' \
  'PERMISSION_ENABLED="false"' \
  'JIRA_ENABLED="true"' \
  'PRODUCTION_ENABLED="true"' \
  'TDD_ENABLED="true"' > "$lpc_dir/skeleton.conf"
lpc_result="$(run_loader "$lpc_dir/skeleton.conf" "$lpc_dir/skeleton")"
assert_eq "Bash (POSIX [ ], set -euo pipefail), pytest e TDD|true|false|true|true" "$lpc_result" "formato do esqueleto: as 5 chaves carregam com o valor do arquivo (inclusive [ ], vírgula e parênteses)"
assert_eq "" "$(cat "$lpc_dir/skeleton.err" 2>/dev/null || echo 'sem stderr')" "formato do esqueleto: nenhum aviso no stderr (nem pela linha '# Exemplo: STACK_DESCRIPTION=...')"

printf '%s\n' 'echo executou' "touch \"$lpc_dir/marker1\"" > "$lpc_dir/commands.conf"
run_loader "$lpc_dir/commands.conf" "$lpc_dir/commands" >/dev/null
assert_not_contains "$(cat "$lpc_dir/commands.out" "$lpc_dir/commands.err" 2>/dev/null)" "executou" "linha 'echo executou' não é executada"
assert_not_exists "$lpc_dir/marker1" "linha 'touch <marker>' não é executada"

printf '%s\n' "STACK_DESCRIPTION=\"\$(touch $lpc_dir/marker2)\"" > "$lpc_dir/subst.conf"
lpc_result="$(run_loader "$lpc_dir/subst.conf" "$lpc_dir/subst")"
assert_not_exists "$lpc_dir/marker2" "\$(...) dentro do valor não é executado"
assert_eq "\$(touch $lpc_dir/marker2)||||" "$lpc_result" "\$(...) dentro do valor vira texto literal em STACK_DESCRIPTION"

printf '%s\n' '# linha 1' "JIRA_ENABLED=\"true\" && touch \"$lpc_dir/marker3\"" > "$lpc_dir/hybrid.conf"
lpc_result="$(run_loader "$lpc_dir/hybrid.conf" "$lpc_dir/hybrid")"
assert_not_exists "$lpc_dir/marker3" "linha 'CHAVE=\"x\" && touch <marker>' não executa o comando"
assert_eq "||||" "$lpc_result" "linha 'CHAVE=\"x\" && touch <marker>' não altera JIRA_ENABLED"
assert_contains "$(cat "$lpc_dir/hybrid.err" 2>/dev/null)" "Aviso: $lpc_dir/hybrid.conf:2: linha de JIRA_ENABLED ignorada" "linha híbrida gera aviso no stderr com arquivo e número da linha"

printf '%s\n' 'SENTRY_ENABLED=true' > "$lpc_dir/unquoted.conf"
lpc_result="$(run_loader "$lpc_dir/unquoted.conf" "$lpc_dir/unquoted")"
assert_eq "||||" "$lpc_result" "valor sem aspas (SENTRY_ENABLED=true) é ignorado"
assert_contains "$(cat "$lpc_dir/unquoted.err" 2>/dev/null)" "Aviso: $lpc_dir/unquoted.conf:1: linha de SENTRY_ENABLED ignorada (formato esperado: SENTRY_ENABLED=\"valor\", sem aspas duplas dentro do valor)" "valor sem aspas gera aviso no stderr"

printf '%s\n' "$(config_keys_blank)" 'FOO="bar"' 'TYPE="review"' 'PATH="/nao/existe"' > "$lpc_dir/unknown.conf"
unknown_result="$(timeout 2 bash -c "source '$LOADER_SH'; config_load '$lpc_dir/unknown.conf' 2>'$lpc_dir/unknown.err'; printf '%s|' \"\$TYPE\"; command -v ls >/dev/null && printf 'ls ok'" 2>/dev/null || true)"
assert_eq "|ls ok" "$unknown_result" "chaves desconhecidas (FOO, TYPE, PATH) não alteram variáveis nem quebram a execução"
assert_eq "" "$(cat "$lpc_dir/unknown.err" 2>/dev/null || echo 'sem stderr')" "chaves desconhecidas não geram aviso"

printf '%s\n' '  PERMISSION_ENABLED="true"' > "$lpc_dir/indented.conf"
lpc_result="$(run_loader "$lpc_dir/indented.conf" "$lpc_dir/indented")"
assert_eq "||true||" "$lpc_result" "linha com espaços no início é aceita"

printf 'JIRA_ENABLED="true"\r' > "$lpc_dir/crlf.conf"
lpc_result="$(run_loader "$lpc_dir/crlf.conf" "$lpc_dir/crlf")"
assert_eq "|||true|" "$lpc_result" "última linha com CRLF e sem \\n final é aceita, sem o \\r no valor"

printf '%s\n' "$(config_keys_blank)" 'STACK_DESCRIPTION_EXTRA="x"' > "$lpc_dir/prefix.conf"
lpc_result="$(run_loader "$lpc_dir/prefix.conf" "$lpc_dir/prefix")"
assert_eq "||||" "$lpc_result" "chave com prefixo parecido (STACK_DESCRIPTION_EXTRA) é ignorada"
assert_eq "" "$(cat "$lpc_dir/prefix.err" 2>/dev/null || echo 'sem stderr')" "chave com prefixo parecido não gera aviso"

config_keys_blank > "$lpc_dir/empty.conf"
lpc_result="$(run_loader "$lpc_dir/empty.conf" "$lpc_dir/empty" "STACK_DESCRIPTION=antes")"
assert_eq "||||" "$lpc_result" "CHAVE=\"\" atribui valor vazio"
assert_eq "" "$(cat "$lpc_dir/empty.err" 2>/dev/null || echo 'sem stderr')" "CHAVE=\"\" não gera aviso"

# Formas "quase certas" de chave conhecida: continuam não aceitas, mas avisam (uma vez só
# por linha), senão a flag ficaria desligada sem explicação.
lpc_near_case=0
for lpc_near_line in 'export JIRA_ENABLED="true"' 'SENTRY_ENABLED = "true"' 'PERMISSION_ENABLED ="true"'; do
  lpc_near_case=$((lpc_near_case + 1))
  lpc_near_key="${lpc_near_line#export }"
  lpc_near_key="${lpc_near_key%%[ =]*}"
  printf '%s\n' '# linha 1' "$lpc_near_line" "$(config_keys_blank "$lpc_near_key")" > "$lpc_dir/near_$lpc_near_case.conf"
  lpc_result="$(run_loader "$lpc_dir/near_$lpc_near_case.conf" "$lpc_dir/near_$lpc_near_case")"
  lpc_near_err="$(cat "$lpc_dir/near_$lpc_near_case.err" 2>/dev/null || true)"
  assert_eq "||||" "$lpc_result" "linha '$lpc_near_line' não altera $lpc_near_key"
  assert_contains "$lpc_near_err" "Aviso: $lpc_dir/near_$lpc_near_case.conf:2: linha de $lpc_near_key ignorada" "linha '$lpc_near_line' gera aviso no stderr com arquivo e número da linha"
  assert_eq "1" "$(grep -c 'Aviso:' "$lpc_dir/near_$lpc_near_case.err" 2>/dev/null || true)" "linha '$lpc_near_line' gera um aviso só"
done

printf '%s\n' "$(config_keys_blank)" 'STACK_DESCRIPTION_EXTRA = "x"' > "$lpc_dir/prefix_spaced.conf"
lpc_result="$(run_loader "$lpc_dir/prefix_spaced.conf" "$lpc_dir/prefix_spaced")"
assert_eq "||||" "$lpc_result" "chave com prefixo parecido e espaço em volta do = (STACK_DESCRIPTION_EXTRA = \"x\") é ignorada"
assert_eq "" "$(cat "$lpc_dir/prefix_spaced.err" 2>/dev/null || echo 'sem stderr')" "chave com prefixo parecido e espaço em volta do = não gera aviso"

echo
echo '== config_load (migrado da suíte do antigo script do auto_scrum, NS-75): aviso de chave ausente (um bloco só, com as linhas a adicionar) =='
miss_dir="$TEST_TMP/missing_keys"
mkdir -p "$miss_dir"

config_keys_blank PRODUCTION_ENABLED > "$miss_dir/only_production.conf"
miss_result="$(run_loader "$miss_dir/only_production.conf" "$miss_dir/only_production")"
miss_err="$(cat "$miss_dir/only_production.err" 2>/dev/null || true)"
assert_eq "||||" "$miss_result" "só PRODUCTION_ENABLED ausente: as outras chaves carregam e PRODUCTION_ENABLED fica vazio"
assert_eq "1" "$(count_warnings "$miss_dir/only_production.err")" "só PRODUCTION_ENABLED ausente: exatamente um aviso no stderr"
assert_eq "$(missing_warning "$miss_dir/only_production.conf" "$production_note_line" 'PRODUCTION_ENABLED="false"')" "$miss_err" "só PRODUCTION_ENABLED ausente: o aviso tem o texto exato, com o caminho do arquivo, a nota e a linha a adicionar"
assert_not_contains "$miss_err" "Existe impacto em produção?" "só PRODUCTION_ENABLED ausente: o aviso não repete a pergunta literal do prompt"
assert_not_contains "$miss_err" "--init" "só PRODUCTION_ENABLED ausente: o aviso não sugere --init (sobrescreveria o arquivo)"

config_keys_blank TDD_ENABLED > "$miss_dir/only_tdd.conf"
run_loader "$miss_dir/only_tdd.conf" "$miss_dir/only_tdd" >/dev/null
miss_err="$(cat "$miss_dir/only_tdd.err" 2>/dev/null || true)"
assert_eq "1" "$(count_warnings "$miss_dir/only_tdd.err")" "só TDD_ENABLED ausente: exatamente um aviso no stderr"
assert_eq "$(missing_warning "$miss_dir/only_tdd.conf" "$tdd_note_line" 'TDD_ENABLED="true"')" "$miss_err" "só TDD_ENABLED ausente: o aviso sugere TDD_ENABLED=\"true\", precedido da nota da chave"
assert_not_contains "$miss_err" "--init" "só TDD_ENABLED ausente: o aviso não sugere --init (sobrescreveria o arquivo)"
assert_not_contains "$miss_err" "ficam desligadas" "só TDD_ENABLED ausente: o cabeçalho do aviso não diz que as opções ausentes ficam desligadas"

printf '%s\n' 'STACK_DESCRIPTION="stack-secreta-19"' 'JIRA_ENABLED="true"' > "$miss_dir/several.conf"
miss_result="$(run_loader "$miss_dir/several.conf" "$miss_dir/several")"
miss_err="$(cat "$miss_dir/several.err" 2>/dev/null || true)"
assert_eq "stack-secreta-19|||true|" "$miss_result" "várias ausentes: as chaves presentes carregam"
assert_eq "1" "$(count_warnings "$miss_dir/several.err")" "várias ausentes: exatamente um aviso no stderr"
assert_eq "$(missing_warning "$miss_dir/several.conf" 'SENTRY_ENABLED="false"' 'PERMISSION_ENABLED="false"' 'JIRA_URL=""' "$production_note_line" 'PRODUCTION_ENABLED="false"' "$tdd_note_line" 'TDD_ENABLED="true"' 'JAIL_ENABLED="false"' 'JAIL_CLIPBOARD=""' 'JAIL_FORWARD_PORTS=""' 'JAIL_ALLOW_HOSTS=""')" "$miss_err" "várias ausentes: um bloco só, com as linhas na ordem de CONFIG_KEYS"
assert_not_contains "$miss_err" "stack-secreta-19" "várias ausentes: o aviso não mostra o valor de STACK_DESCRIPTION"

: > "$miss_dir/empty_file.conf"
miss_result="$(run_loader "$miss_dir/empty_file.conf" "$miss_dir/empty_file")"
assert_eq "||||" "$miss_result" "arquivo vazio (0 byte): todas as chaves ficam vazias"
assert_eq "1" "$(count_warnings "$miss_dir/empty_file.err")" "arquivo vazio (0 byte): exatamente um aviso no stderr"
assert_eq "$(missing_warning "$miss_dir/empty_file.conf" 'STACK_DESCRIPTION=""' 'SENTRY_ENABLED="false"' 'PERMISSION_ENABLED="false"' 'JIRA_ENABLED="false"' 'JIRA_URL=""' "$production_note_line" 'PRODUCTION_ENABLED="false"' "$tdd_note_line" 'TDD_ENABLED="true"' 'JAIL_ENABLED="false"' 'JAIL_CLIPBOARD=""' 'JAIL_FORWARD_PORTS=""' 'JAIL_ALLOW_HOSTS=""')" "$(cat "$miss_dir/empty_file.err" 2>/dev/null || true)" "arquivo vazio (0 byte): o aviso lista as onze chaves na ordem de CONFIG_KEYS"

# Contam como ausentes: o leitor não vê a chave em nenhum destes. A linha vem depois das
# outras chaves, então o bloco só pode listar a chave do caso.
miss_absent_case=0
for miss_absent in \
  'PRODUCTION_ENABLED|# PRODUCTION_ENABLED="true"' \
  'PRODUCTION_ENABLED|PRODUCTION_ENABLED_OLD="true"' \
  'JIRA_ENABLED|JIRA_ENABLE="true"' \
  'JIRA_ENABLED|# JIRA_ENABLED="true"' \
  'JIRA_ENABLED|JIRA_ENABLED_OLD="true"' \
  'STACK_DESCRIPTION|# STACK_DESCRIPTION="x"'; do
  miss_absent_case=$((miss_absent_case + 1))
  miss_absent_key="${miss_absent%%|*}"
  miss_absent_line="${miss_absent#*|}"
  miss_absent_file="$miss_dir/absent_$miss_absent_case.conf"
  printf '%s\n' "$(config_keys_blank "$miss_absent_key")" "$miss_absent_line" > "$miss_absent_file"
  case "$miss_absent_key" in
    PRODUCTION_ENABLED) miss_expected="$(missing_warning "$miss_absent_file" "$production_note_line" 'PRODUCTION_ENABLED="false"')" ;;
    JIRA_ENABLED) miss_expected="$(missing_warning "$miss_absent_file" 'JIRA_ENABLED="false"')" ;;
    *) miss_expected="$(missing_warning "$miss_absent_file" 'STACK_DESCRIPTION=""')" ;;
  esac
  miss_result="$(run_loader "$miss_absent_file" "$miss_dir/absent_$miss_absent_case")"
  assert_eq "||||" "$miss_result" "linha '$miss_absent_line': $miss_absent_key fica vazia"
  assert_eq "1" "$(count_warnings "$miss_dir/absent_$miss_absent_case.err")" "linha '$miss_absent_line': exatamente um aviso no stderr"
  assert_eq "$miss_expected" "$(cat "$miss_dir/absent_$miss_absent_case.err" 2>/dev/null || true)" "linha '$miss_absent_line': o aviso de chave ausente lista só $miss_absent_key"
done

# Linha fora do formato conta como presente: sai só o aviso de formato, que já aponta
# arquivo e linha — dois avisos pro mesmo problema seriam ruído. JIRA_ENABLED=TRUE também
# garante que linha fora do formato não recebe aviso de valor.
miss_bad_case=0
for miss_bad_line in 'PRODUCTION_ENABLED=true' 'PRODUCTION_ENABLED="true" # comentário' 'export PRODUCTION_ENABLED="true"' 'PRODUCTION_ENABLED = "true"' 'STACK_DESCRIPTION=x' 'JIRA_ENABLED=TRUE'; do
  miss_bad_case=$((miss_bad_case + 1))
  miss_bad_key="${miss_bad_line#export }"
  miss_bad_key="${miss_bad_key%%[ =]*}"
  miss_bad_file="$miss_dir/malformed_$miss_bad_case.conf"
  printf '%s\n' '# linha 1' "$miss_bad_line" "$(config_keys_blank "$miss_bad_key")" > "$miss_bad_file"
  miss_result="$(run_loader "$miss_bad_file" "$miss_dir/malformed_$miss_bad_case")"
  miss_err="$(cat "$miss_dir/malformed_$miss_bad_case.err" 2>/dev/null || true)"
  assert_eq "||||" "$miss_result" "linha '$miss_bad_line': $miss_bad_key fica vazia"
  assert_eq "1" "$(count_warnings "$miss_dir/malformed_$miss_bad_case.err")" "linha '$miss_bad_line': exatamente um aviso no stderr"
  assert_contains "$miss_err" "$miss_bad_file:2: linha de $miss_bad_key ignorada" "linha '$miss_bad_line': o aviso é o de formato, com arquivo e número da linha"
  assert_eq "0" "$(count_missing_warnings "$miss_dir/malformed_$miss_bad_case.err")" "linha '$miss_bad_line': conta como presente, sem aviso de chave ausente"
done

# Com a linha e um valor aceito, nenhum aviso (inclusive "", que não liga a pergunta).
miss_with_case=0
for miss_value in true false ""; do
  miss_with_case=$((miss_with_case + 1))
  printf '%s\n' "$(config_keys_blank PRODUCTION_ENABLED)" "PRODUCTION_ENABLED=\"$miss_value\"" > "$miss_dir/with_$miss_with_case.conf"
  miss_result="$(run_loader "$miss_dir/with_$miss_with_case.conf" "$miss_dir/with_$miss_with_case")"
  assert_eq "||||$miss_value" "$miss_result" "PRODUCTION_ENABLED=\"$miss_value\": o valor é carregado"
  assert_eq "" "$(cat "$miss_dir/with_$miss_with_case.err" 2>/dev/null || echo 'sem stderr')" "PRODUCTION_ENABLED=\"$miss_value\": nenhum aviso no stderr"
done

miss_continue="$(timeout 2 bash -c "source '$LOADER_SH'; config_load '$miss_dir/empty_file.conf' 2>/dev/null; printf fim" 2>/dev/null || true)"
assert_eq "fim" "$miss_continue" "o aviso de chave ausente não interrompe: config_load retorna 0"

echo
echo '== config_load (migrado da suíte do antigo script do auto_scrum, NS-75): aviso de valor inválido em chave liga/desliga (um por linha, o valor continua atribuído) =='
val_dir="$TEST_TMP/invalid_toggle_value"
mkdir -p "$val_dir"

# Nas fixtures, a linha testada vai sempre por último: o número dela é o wc -l do arquivo.
val_case=0
for val_key in SENTRY_ENABLED PERMISSION_ENABLED JIRA_ENABLED PRODUCTION_ENABLED TDD_ENABLED; do
  case "$val_key" in
    PRODUCTION_ENABLED) val_off="$production_note" ;;
    TDD_ENABLED) val_off="$tdd_note" ;;
    *) val_off="$default_off_note" ;;
  esac
  for val_value in TRUE True sim; do
    val_case=$((val_case + 1))
    val_label="$val_key=\"$val_value\""
    val_file="$val_dir/invalid_$val_case.conf"
    printf '%s\n' "$(config_keys_blank "$val_key")" "$val_label" > "$val_file"
    val_line="$(wc -l < "$val_file")"
    run_loader "$val_file" "$val_dir/invalid_$val_case" >/dev/null
    val_err="$(cat "$val_dir/invalid_$val_case.err" 2>/dev/null || true)"
    assert_eq "1" "$(count_warnings "$val_dir/invalid_$val_case.err")" "$val_label: exatamente um aviso no stderr"
    assert_eq "$(value_warning "$val_file:$val_line" "$val_key" "$val_value" "$val_off")" "$val_err" "$val_label: o aviso de valor tem o texto exato (arquivo, linha, chave, valor, valores aceitos e opção desligada)"
    assert_eq "0" "$(count_missing_warnings "$val_dir/invalid_$val_case.err")" "$val_label: a linha conta como presente, sem aviso de chave ausente"
    assert_eq "$val_value" "$(loaded_value "$val_file" "$val_key")" "$val_label: a variável recebe o valor literal (o leitor não mudou)"
    if [ "$val_key" = "PRODUCTION_ENABLED" ]; then
      assert_not_contains "$val_err" "Existe impacto em produção?" "$val_label: o aviso não repete a pergunta literal do prompt"
    fi
  done
done

val_case=0
for val_key in SENTRY_ENABLED PERMISSION_ENABLED JIRA_ENABLED PRODUCTION_ENABLED TDD_ENABLED; do
  for val_value in true false ""; do
    val_case=$((val_case + 1))
    val_label="$val_key=\"$val_value\""
    val_file="$val_dir/accepted_$val_case.conf"
    printf '%s\n' "$(config_keys_blank "$val_key")" "$val_label" > "$val_file"
    run_loader "$val_file" "$val_dir/accepted_$val_case" >/dev/null
    assert_eq "" "$(cat "$val_dir/accepted_$val_case.err" 2>/dev/null || echo 'sem stderr')" "$val_label: valor aceito, nenhum aviso no stderr"
    assert_eq "$val_value" "$(loaded_value "$val_file" "$val_key")" "$val_label: o valor é carregado"
  done
done

# TDD_ENABLED é a única flag ligada por padrão: o aviso de valor diz que a TDD continua
# ligada, e não que a opção está desligada.
val_file="$val_dir/tdd_sim.conf"
printf '%s\n' "$(config_keys_blank TDD_ENABLED)" 'TDD_ENABLED="sim"' > "$val_file"
run_loader "$val_file" "$val_dir/tdd_sim" >/dev/null
assert_not_contains "$(cat "$val_dir/tdd_sim.err" 2>/dev/null || true)" "a opção está desligada" "TDD_ENABLED=\"sim\": o aviso não diz que a opção está desligada"
assert_contains "$(cat "$val_dir/tdd_sim.err" 2>/dev/null || true)" "continua ligada" "TDD_ENABLED=\"sim\": o aviso diz que a TDD continua ligada"

# Guardas do lado perigoso: nada além de uma linha TDD_ENABLED="false" válida desliga a TDD.
# A linha híbrida não é aplicada (só o aviso de formato, e ela conta como presente); a
# comentada não é vista pelo leitor (só o aviso de chave ausente, que sugere "true").
val_file="$val_dir/tdd_hybrid.conf"
printf '%s\n' "$(config_keys_blank TDD_ENABLED)" "TDD_ENABLED=\"false\" && touch \"$val_dir/tdd_marker\"" > "$val_file"
run_loader "$val_file" "$val_dir/tdd_hybrid" >/dev/null
assert_eq "" "$(loaded_value "$val_file" TDD_ENABLED)" "linha 'TDD_ENABLED=\"false\" && touch <marker>': TDD_ENABLED não recebe \"false\""
assert_not_exists "$val_dir/tdd_marker" "linha 'TDD_ENABLED=\"false\" && touch <marker>': o comando não é executado"
assert_eq "1" "$(count_warnings "$val_dir/tdd_hybrid.err")" "linha 'TDD_ENABLED=\"false\" && touch <marker>': exatamente um aviso"
assert_eq "Aviso: $val_file:$(wc -l < "$val_file"): linha de TDD_ENABLED ignorada (formato esperado: TDD_ENABLED=\"valor\", sem aspas duplas dentro do valor)" "$(cat "$val_dir/tdd_hybrid.err" 2>/dev/null || true)" "linha 'TDD_ENABLED=\"false\" && touch <marker>': só o aviso de formato, sem aviso de chave ausente"

val_file="$val_dir/tdd_commented.conf"
printf '%s\n' "$(config_keys_blank TDD_ENABLED)" '# TDD_ENABLED="false"' > "$val_file"
run_loader "$val_file" "$val_dir/tdd_commented" >/dev/null
assert_eq "" "$(loaded_value "$val_file" TDD_ENABLED)" "linha '# TDD_ENABLED=\"false\"': TDD_ENABLED não recebe \"false\""
assert_eq "$(missing_warning "$val_file" "$tdd_note_line" 'TDD_ENABLED="true"')" "$(cat "$val_dir/tdd_commented.err" 2>/dev/null || true)" "linha '# TDD_ENABLED=\"false\"': só o aviso de chave ausente, sugerindo TDD_ENABLED=\"true\" com a nota"

# STACK_DESCRIPTION é texto livre: nenhum valor gera aviso de valor.
val_case=0
for val_value in "" TRUE sim "Django, DRF"; do
  val_case=$((val_case + 1))
  val_label="STACK_DESCRIPTION=\"$val_value\""
  val_file="$val_dir/stack_$val_case.conf"
  printf '%s\n' "$(config_keys_blank STACK_DESCRIPTION)" "$val_label" > "$val_file"
  run_loader "$val_file" "$val_dir/stack_$val_case" >/dev/null
  assert_eq "" "$(cat "$val_dir/stack_$val_case.err" 2>/dev/null || echo 'sem stderr')" "$val_label: STACK_DESCRIPTION não é checada, nenhum aviso no stderr"
done

val_file="$val_dir/two_lines.conf"
printf '%s\n' "$(config_keys_blank)" 'SENTRY_ENABLED="TRUE"' 'PERMISSION_ENABLED="sim"' > "$val_file"
val_line="$(wc -l < "$val_file")"
run_loader "$val_file" "$val_dir/two_lines" >/dev/null
assert_eq "2" "$(count_warnings "$val_dir/two_lines.err")" "duas linhas com valor inválido: dois avisos no stderr"
assert_eq "$(value_warning "$val_file:$((val_line - 1))" SENTRY_ENABLED TRUE "$default_off_note")"$'\n'"$(value_warning "$val_file:$val_line" PERMISSION_ENABLED sim "$default_off_note")" "$(cat "$val_dir/two_lines.err" 2>/dev/null || true)" "duas linhas com valor inválido: um aviso por linha (as duas últimas), na ordem do arquivo"

val_file="$val_dir/invalid_and_missing.conf"
printf '%s\n' 'JIRA_ENABLED="sim"' > "$val_file"
run_loader "$val_file" "$val_dir/invalid_and_missing" >/dev/null
assert_eq "2" "$(count_warnings "$val_dir/invalid_and_missing.err")" "valor inválido e chaves ausentes: dois avisos no stderr"
assert_eq "$(value_warning "$val_file:1" JIRA_ENABLED sim "$default_off_note")"$'\n'"$(missing_warning "$val_file" 'STACK_DESCRIPTION=""' 'SENTRY_ENABLED="false"' 'PERMISSION_ENABLED="false"' 'JIRA_URL=""' "$production_note_line" 'PRODUCTION_ENABLED="false"' "$tdd_note_line" 'TDD_ENABLED="true"' 'JAIL_ENABLED="false"' 'JAIL_CLIPBOARD=""' 'JAIL_FORWARD_PORTS=""' 'JAIL_ALLOW_HOSTS=""')" "$(cat "$val_dir/invalid_and_missing.err" 2>/dev/null || true)" "valor inválido e chaves ausentes: primeiro o de valor (:1:), depois o de chave ausente, que não lista JIRA_ENABLED"

val_file="$val_dir/control_char.conf"
val_raw="a"$'\e'"[31mb"
printf '%s\n' "$(config_keys_blank PERMISSION_ENABLED)" "PERMISSION_ENABLED=\"$val_raw\"" > "$val_file"
run_loader "$val_file" "$val_dir/control_char" >/dev/null
assert_contains "$(cat "$val_dir/control_char.err" 2>/dev/null || true)" 'valor "a?[31mb"' "caractere de controle no valor: sai como ? no aviso"
assert_eq "0" "$(grep -c $'\e' "$val_dir/control_char.err" 2>/dev/null || true)" "caractere de controle no valor: nenhum byte ESC no stderr"
assert_eq "$val_raw" "$(loaded_value "$val_file" PERMISSION_ENABLED)" "caractere de controle no valor: a variável recebe o valor bruto, com o ESC"

# Com LC_ALL=C, [![:print:]] também trocaria os bytes de "não" por "?"; a troca usa
# [[:cntrl:]], que nesse locale só pega os controles ASCII. O LC_ALL=C vai no setup porque o
# bash reaplica o locale quando LC_ALL muda.
val_file="$val_dir/non_ascii.conf"
printf '%s\n' "$(config_keys_blank JIRA_ENABLED)" 'JIRA_ENABLED="não"' > "$val_file"
run_loader "$val_file" "$val_dir/non_ascii" "LC_ALL=C" >/dev/null
assert_eq "$(value_warning "$val_file:$(wc -l < "$val_file")" JIRA_ENABLED "não" "$default_off_note")" "$(cat "$val_dir/non_ascii.err" 2>/dev/null || true)" "valor com acento sob LC_ALL=C: sai intacto no aviso (a troca usa [[:cntrl:]], não [![:print:]])"
assert_not_contains "$(cat "$val_dir"/*.err 2>/dev/null || true)" "--init" "nenhum aviso desta seção sugere --init"

echo
echo "== lib/config/config.sh: nenhuma chave concreta na parte genérica da biblioteca nem nos testes dela =="
# As chaves concretas moram só em lib/config/keys.sh (e na suíte dele). Elas vêm do próprio
# registro, então este teste cobre sozinho as chaves futuras. -w não casa um nome mais longo
# (o _ conta como caractere de palavra).
LIB_CONFIG_SH="$SCRIPT_DIR/../config/config.sh"
LIB_TEST_CONFIG_SH="$SCRIPT_DIR/test_config.sh"
concrete_keys="$(timeout 2 bash -c "source '$LOADER_SH'; printf '%s\n' \"\${CONFIG_KEYS[@]}\"" 2>/dev/null || true)"
# Só garante que o laço abaixo não roda vazio, sem fixar a quantidade de chaves.
assert_eq "true" "$([ -n "$concrete_keys" ] && echo true || echo false)" "o registro do nick tem pelo menos uma chave"
for registered_key in $concrete_keys; do
  assert_eq "" "$(grep -nw "$registered_key" "$LIB_CONFIG_SH" || true)" "lib/config/config.sh não cita $registered_key"
  assert_eq "" "$(grep -nw "$registered_key" "$LIB_TEST_CONFIG_SH" || true)" "lib/tests/test_config.sh não cita $registered_key"
done

echo
echo "== chave nova só no registro aparece no esqueleto e nos dois avisos =="
newkey_dir="$TEST_TMP/new_key"
mkdir -p "$newkey_dir"
newkey_setup="config_register_key NEW_X_ENABLED 'false' '' 'NEW_X_ENABLED: chave extra de teste.'"
newkey_skeleton="$(timeout 2 bash -c "source '$LOADER_SH'; $newkey_setup; config_print_skeleton nick" 2>/dev/null || true)"
assert_contains "$newkey_skeleton" $'# NEW_X_ENABLED: chave extra de teste.\nNEW_X_ENABLED="false"' "a chave extra aparece no esqueleto, com o comentário e NEW_X_ENABLED=\"false\""
config_keys_blank > "$newkey_dir/without.conf"
run_loader "$newkey_dir/without.conf" "$newkey_dir/without" "$newkey_setup" >/dev/null
assert_eq "$(missing_warning "$newkey_dir/without.conf" 'NEW_X_ENABLED="false"')" "$(cat "$newkey_dir/without.err" 2>/dev/null || true)" "a chave extra entra no aviso de chave ausente"
printf '%s\n' "$(config_keys_blank)" 'NEW_X_ENABLED="sim"' > "$newkey_dir/invalid.conf"
run_loader "$newkey_dir/invalid.conf" "$newkey_dir/invalid" "$newkey_setup" >/dev/null
assert_eq "$(value_warning "$newkey_dir/invalid.conf:$(wc -l < "$newkey_dir/invalid.conf")" NEW_X_ENABLED sim "$default_off_note")" "$(cat "$newkey_dir/invalid.err" 2>/dev/null || true)" "a chave extra com \"sim\" recebe o aviso de valor"

echo
echo "== shellcheck -x em lib/config/keys.sh e nesta suíte =="
if command -v shellcheck > /dev/null 2>&1; then
  for checked in "$KEYS_SH" "$SCRIPT_DIR/test_keys.sh"; do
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

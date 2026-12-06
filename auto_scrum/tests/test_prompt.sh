#!/usr/bin/env bash
#
# test_prompt: testes em bash puro (sem framework) da montagem do prompt das etapas do
# auto_scrum (auto_scrum/prompt.sh) e dos templates (auto_scrum/templates/). O NS-75 tirou o
# script de linha de comando do repositório, e estes testes vieram da suíte dele: cada caso roda
# num bash -c separado que carrega lib/config/config.sh, lib/config/keys.sh (com
# config_register_nick_keys), lib/config/bridge.sh e o prompt.sh, como faz o bin/nick-agent, e
# chama as funções do prompt.sh direto (build_*_blocks, render_prompt, jira_id_valid,
# warn_legacy_plan, prompt_logs_dir). Os testes de ponta a ponta das flags (PRODUCTION_ENABLED e
# TDD_ENABLED em cada ponto de entrada) carregam um .nick/nick.conf pela ponte
# (config_bridge_load, com o nick deste checkout, NS-77) e montam o prompt pelo render_prompt.
# Nada é escrito no repositório. Achada pelo tests/run_all.sh (make test) sozinha.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROMPT_SH="$SCRIPT_DIR/../prompt.sh"
CONFIG_SH="$SCRIPT_DIR/../../lib/config/config.sh"
KEYS_SH="$SCRIPT_DIR/../../lib/config/keys.sh"
BRIDGE_SH="$SCRIPT_DIR/../../lib/config/bridge.sh"
TEMPLATES_DIR="$(cd "$SCRIPT_DIR/../templates" && pwd)"

failures=0

# Diretório-base temporário único da suíte: cada teste usa um subdiretório dele, e nada é
# escrito dentro do repositório.
TEST_TMP="$(mktemp -d)"
trap 'rm -rf "$TEST_TMP"' EXIT

# Os assert_* (e o contador failures que eles incrementam) vêm do helper compartilhado.
# shellcheck source=SCRIPTDIR/../../lib/tests/assert.sh
source "$SCRIPT_DIR/../../lib/tests/assert.sh"
# shellcheck source=SCRIPTDIR/../../tests/nick_bin.sh
source "$SCRIPT_DIR/../../tests/nick_bin.sh"

# O nick deste checkout: a configuração é lida por ele (`nick __bridge config load`), como no
# bin/nick-agent.
NICK_BIN_PATH="$(nick_test_bin)"

# LOADER_SH: carrega a configuração (as duas partes da biblioteca, com as chaves do nick
# registradas, e a ponte) e o prompt.sh, na ordem do bin/nick-agent. O NICK_PROMPT_LOGS_DIR de
# quem roda a suíte nunca conta: cada caso que precisa dele o define.
LOADER_SH="$TEST_TMP/loader.sh"
cat > "$LOADER_SH" << LOADER
unset NICK_PROMPT_LOGS_DIR
source '$CONFIG_SH'
source '$KEYS_SH'
source '$BRIDGE_SH'
config_register_nick_keys
source '$PROMPT_SH'
LOADER

# config_keys_blank [except_key]: imprime uma linha CHAVE="" pra cada chave registrada, menos
# <except_key>. Serve pra montar fixtures completas, que não disparam o aviso de chave ausente.
config_keys_blank() {
  local except_key="${1:-}"
  timeout 2 bash -c "source '$LOADER_SH'; for key in \"\${CONFIG_KEYS[@]}\"; do [ \"\$key\" = '$except_key' ] || printf '%s=\"\"\n' \"\$key\"; done"
}

# run_render <case_dir> <conf> <type> [answers]: num bash separado, com o cwd em <case_dir>/cwd
# (criado com um .nick/nick.conf de conteúdo <conf>), carrega a configuração pela ponte
# (config_bridge_load com o nick deste checkout; os avisos vão para <case_dir>/output), roda
# [answers] (as atribuições das respostas, globais do prompt.sh: TITLE=..., JIRA_ID=...), monta
# os blocos (build_prompt_blocks) e grava o prompt de <type> em <case_dir>/logs/<type>.md
# (render_prompt, com os templates reais): o caminho do --render do bin/nick-agent, sem a jail e
# sem o claude. Imprime o código de saída.
run_render() {
  local case_dir="$1" conf="$2" type="$3" answers="${4:-:}" rc=0
  mkdir -p "$case_dir/cwd/.nick" "$case_dir/logs"
  printf '%s\n' "$conf" > "$case_dir/cwd/.nick/nick.conf"
  (cd "$case_dir/cwd" && timeout 5 bash -c "source '$LOADER_SH'; config_bridge_load '$NICK_BIN_PATH' \"\$(config_cwd_file)\"; $answers; build_prompt_blocks; render_prompt '$TEMPLATES_DIR' '$type' '$case_dir/logs/$type.md'" \
    < /dev/null > "$case_dir/output" 2>&1) || rc=$?
  printf '%s' "$rc"
}

# exchange_expected_block: o bloco da troca que fecha o prompt de toda etapa, escrito aqui à
# mão (e não lido do prompt.sh) para o teste pegar mudança no texto.
exchange_expected_block() {
  cat <<'EOF'
## Troca de arquivos com o usuário

Use a pasta `.nick/troca/`, na raiz do projeto, para trocar arquivos com o usuário:
- é lá que ele coloca o que quer que você veja (prints, anexos, exemplos); quando ele citar um
  arquivo de fora do projeto (ex: em ~/Downloads), peça para ele copiar para essa pasta, porque
  fora do projeto você pode não ter acesso (ex: com a jail do nick ligada);
- é lá que você salva o que entregar para ele conferir (ex: relatórios), menos o que o prompt
  mandar gravar em outro lugar (ex: os prints de validação de um ticket).
O conteúdo dessa pasta não é versionado (o nick cria em `.nick/` um .gitignore que ignora tudo
ali, menos a configuração).
EOF
}


# Nota de PRODUCTION_ENABLED: é a única chave com texto próprio nos avisos, porque o padrão
# desligado dela tira do prompt do PO uma pergunta que já existia.
production_note='a pergunta de impacto em produção está desligada no prompt do PO. Use "true" para ligá-la ou "false" para mantê-la desligada.'
production_note_line="# PRODUCTION_ENABLED: $production_note"
# Nota de TDD_ENABLED: é a única flag ligada por padrão, então a nota diz que a TDD continua
# ligada (e não "a opção está desligada.").
tdd_note='a metodologia TDD continua ligada nos prompts de Tech Leader, Desenvolvimento e Review. Use "false" só em projeto sem testes automatizados.'
tdd_note_line="# TDD_ENABLED: $tdd_note"

# Parágrafos de reaproveitamento de Tech Leader, Desenvolvimento e Review: o mesmo texto em
# qualquer projeto (não dependem de TDD_ENABLED nem de STACK_DESCRIPTION). As referências
# fixas dos prompts são montadas a partir deles.
reuse_tl_text='Antes de planejar, procure no projeto o que já existe e pode ser reaproveitado: classes,
funções, componentes e afins; bibliotecas que o projeto já usa como dependência (não planeje
uma nova que faça o mesmo); e os padrões e convenções da base (o código novo deve ser escrito
do mesmo jeito que o código parecido que já existe). Prefira reaproveitar a criar algo novo.
Se o existente quase serve, prefira adaptá-lo: a adaptação entra no escopo do ticket, mas não
pode mudar o comportamento do que já funciona. Reaproveite só quando houver reuso real — a
semelhança superficial não justifica forçar uma abstração comum. O plano deve dizer o que
será reaproveitado, qual adaptação no código existente é necessária e como verificar que o
comportamento anterior se manteve; inclua essa verificação nos critérios de aceite.'
reuse_dev_text='Siga o reaproveitamento previsto no plano. Se precisar de algo que o plano não previu,
procure antes no projeto o que já existe — classes, funções, componentes e afins,
bibliotecas que o projeto já usa como dependência (não adicione uma nova que faça o mesmo)
e os padrões e convenções da base (escreva do mesmo jeito que o código parecido que já
existe) — e prefira reaproveitar a criar algo novo. Reaproveite só quando houver reuso real:
a semelhança superficial não justifica forçar uma abstração comum. Adaptar código existente
não pode mudar o comportamento do que já funciona. Se o reaproveitamento exigir adaptar
código existente de um jeito que o plano não previu, avise o analista antes de fazer a
adaptação.'
reuse_review_text='Trate como problema o código novo que duplica algo que já existe no projeto (classes,
funções, componentes e afins, ou um padrão/convenção da base escrito de outro jeito) e a
dependência nova que faz o mesmo que uma já presente; na sugestão de correção, diga o que
reaproveitar. Só é duplicação quando há reuso real: a semelhança superficial não justifica
forçar uma abstração comum. Adaptar código existente não pode mudar o comportamento do que
já funciona: confira que as adaptações feitas em código existente mantiveram o
comportamento anterior.'
# Frases-chave que os três papéis compartilham, comparadas com as quebras de linha do prompt
# trocadas por espaço (no texto, cada uma quebra linha em lugar diferente).
reuse_key_phrases=('não pode mudar o comportamento do que já funciona' 'semelhança superficial não justifica forçar uma abstração comum')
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

# count_missing_warnings <file>: imprime quantos avisos de chave ausente há em <file>
# (nada, se o arquivo não existir).
count_missing_warnings() {
  local file="$1"
  grep -cF "$missing_marker" "$file" 2>/dev/null || true
}

# count_warnings <file>: imprime quantos avisos há em <file> (linhas que começam com
# "Aviso:"; nada, se o arquivo não existir).
count_warnings() {
  local file="$1"
  grep -c '^Aviso:' "$file" 2>/dev/null || true
}

# value_warning <arquivo:linha> <chave> <valor> <desligada>: imprime, sem \n final, o texto
# exato do aviso de valor inválido.
value_warning() {
  local location="$1" key="$2" value="$3" off="$4"
  printf '%s' "Aviso: $location: valor \"$value\" inválido para $key (valores aceitos: \"true\", \"false\" ou \"\") — $off"
}


# template_vars <file>: imprime, numa linha só e separadas por espaço, as variáveis
# referenciadas no fonte de um template ($VAR ou ${VAR}), ordenadas e sem repetição.
template_vars() {
  local file="$1"
  # shellcheck disable=SC2016
  # Aspas simples intencionais: '${}' é a lista de caracteres pro tr apagar, não expansão.
  { grep -oE '\$\{?[A-Za-z_][A-Za-z0-9_]*\}?' "$file" 2>/dev/null || true; } | tr -d '${}' | LC_ALL=C sort -u | paste -sd ' ' -
}

# As respostas de exemplo das etapas: o link do Sentry e a descrição longa (o texto que o editor
# da descrição gravaria).
sentry_link="https://sentry.example.com/organizations/acme/issues/42/"
fake_editor_text="descrição vinda do editor falso"

echo "== prompt.sh: JIRA_LINK exportada e na lista do envsubst do render_prompt =="
export_block="$(grep -A3 '^  export ' "$PROMPT_SH")"
assert_contains "$export_block" "JIRA_LINK" "JIRA_LINK está na lista de export do render_prompt"
envsubst_line="$(grep -F "envsubst '" "$PROMPT_SH")"
# shellcheck disable=SC2016
# Aspas simples intencionais: '$JIRA_LINK' é o texto literal buscado dentro da linha do
# envsubst, não uma variável pra expandir aqui.
assert_contains "$envsubst_line" '$JIRA_LINK' "\$JIRA_LINK está na string de variáveis passada pro envsubst"

echo
echo "== template po_jira.md: renderização via envsubst =="
PO_JIRA_TEMPLATE="$SCRIPT_DIR/../templates/po_jira.md"
if [ -f "$PO_JIRA_TEMPLATE" ]; then
  # shellcheck disable=SC2016
  # Aspas simples intencionais: é a lista de variáveis pro envsubst expandir, não
  # queremos que o bash expanda antes (mesmo padrão do envsubst do render_prompt).
  rendered="$(PO_VALIDATION_BLOCK="[validação de exemplo]" PO_TICKET_FORMAT_BLOCK="[formato de exemplo]" JIRA_LINK="https://jira.example.com/browse/SC-999" DESCRIPTION="descrição extra de exemplo" envsubst '$PO_VALIDATION_BLOCK $PO_TICKET_FORMAT_BLOCK $JIRA_LINK $DESCRIPTION' < "$PO_JIRA_TEMPLATE")"
  assert_contains "$rendered" "https://jira.example.com/browse/SC-999" "JIRA_LINK de exemplo aparece literalmente no output"
  assert_contains "$rendered" "descrição extra de exemplo" "DESCRIPTION de exemplo aparece literalmente no output"
  # shellcheck disable=SC2016
  # Aspas simples intencionais: '${' é o texto literal buscado no output renderizado.
  assert_not_contains "$rendered" '${' "nenhuma variável \${...} sobra sem substituir no output"
else
  echo "  FAIL: templates/po_jira.md não existe"
  failures=$((failures + 1))
fi

echo
echo "== build_tech_leader_blocks: monta TECH_LEADER_PLAN_RULES_BLOCK (compartilhado entre tech_leader.md e tech_leader_jira.md) =="
tl_rules_result="$(timeout 2 bash -c "source '$LOADER_SH'; build_tdd_blocks; build_tech_leader_blocks; printf '%s' \"\$TECH_LEADER_PLAN_RULES_BLOCK\"")"
assert_contains "$tl_rules_result" "## Critérios de aceite" "TECH_LEADER_PLAN_RULES_BLOCK inclui a seção Critérios de aceite"
assert_contains "$tl_rules_result" "## Habilidades necessárias" "TECH_LEADER_PLAN_RULES_BLOCK inclui a seção Habilidades necessárias"
assert_contains "$tl_rules_result" "metodologia TDD" "TECH_LEADER_PLAN_RULES_BLOCK menciona a metodologia TDD"
assert_contains "$tl_rules_result" "$reuse_tl_text" "TECH_LEADER_PLAN_RULES_BLOCK inclui a regra de reaproveitar o que já existe"

echo
echo "== prompt.sh: TECH_LEADER_PLAN_RULES_BLOCK exportada e na lista do envsubst =="
export_block="$(grep -A3 '^  export ' "$PROMPT_SH")"
assert_contains "$export_block" "TECH_LEADER_PLAN_RULES_BLOCK" "TECH_LEADER_PLAN_RULES_BLOCK está na lista de export do render_prompt"
envsubst_line="$(grep -F "envsubst '" "$PROMPT_SH")"
# shellcheck disable=SC2016
# Aspas simples intencionais: '$TECH_LEADER_PLAN_RULES_BLOCK' é o texto literal buscado
# dentro da linha do envsubst, não uma variável pra expandir aqui.
assert_contains "$envsubst_line" '$TECH_LEADER_PLAN_RULES_BLOCK' "\$TECH_LEADER_PLAN_RULES_BLOCK está na string de variáveis passada pro envsubst"

echo
echo "== templates tech_leader.md / tech_leader_jira.md: regra compartilhada não duplicada como texto literal =="
TECH_LEADER_TEMPLATE="$SCRIPT_DIR/../templates/tech_leader.md"
TECH_LEADER_JIRA_TEMPLATE="$SCRIPT_DIR/../templates/tech_leader_jira.md"
for tpl in "$TECH_LEADER_TEMPLATE" "$TECH_LEADER_JIRA_TEMPLATE"; do
  tpl_src="$(cat "$tpl")"
  # shellcheck disable=SC2016
  # Aspas simples intencionais: '${TECH_LEADER_PLAN_RULES_BLOCK}' é o texto literal buscado
  # no fonte do template, não uma variável pra expandir aqui.
  assert_contains "$tpl_src" '${TECH_LEADER_PLAN_RULES_BLOCK}' "$(basename "$tpl") usa \${TECH_LEADER_PLAN_RULES_BLOCK} em vez de repetir o texto"
  assert_not_contains "$tpl_src" "O plano deve ser pensado para ser executado usando a metodologia TDD" "$(basename "$tpl") não duplica o texto da regra de TDD (deve vir só de TECH_LEADER_PLAN_RULES_BLOCK)"
  assert_not_contains "$tpl_src" "Antes de planejar, procure no projeto o que já existe" "$(basename "$tpl") não duplica o texto da regra de reaproveitamento (deve vir só de TECH_LEADER_PLAN_RULES_BLOCK)"
done

echo
echo "== template tech_leader.md: renderização via envsubst =="
if [ -f "$TECH_LEADER_TEMPLATE" ]; then
  # shellcheck disable=SC2016
  # Aspas simples intencionais: é a lista de variáveis pro envsubst expandir, não
  # queremos que o bash expanda antes (mesmo padrão dos outros templates).
  rendered_tl="$(STACK_BLOCK_TL=" especialista em stack de exemplo." SENTRY_BLOCK_TL="[bloco de sentry de exemplo]" TECH_LEADER_PLAN_RULES_BLOCK="[regras de exemplo]" JIRA_ID="SC-555" TITLE="título de exemplo" DESCRIPTION="descrição de exemplo" envsubst '$STACK_BLOCK_TL $SENTRY_BLOCK_TL $TECH_LEADER_PLAN_RULES_BLOCK $JIRA_ID $TITLE $DESCRIPTION' < "$TECH_LEADER_TEMPLATE")"
  assert_contains "$rendered_tl" "[regras de exemplo]" "TECH_LEADER_PLAN_RULES_BLOCK de exemplo aparece literalmente no output"
  assert_contains "$rendered_tl" "SC-555" "JIRA_ID de exemplo aparece literalmente no output"
  assert_contains "$rendered_tl" "monte o plano de
ação em .nick/docs/SC-555/plan.md." "o plano vai em .nick/docs/<ID>/plan.md"
  assert_contains "$rendered_tl" "Se já existir o arquivo .nick/docs/SC-555/plan.md, pergunte antes de sobrescrever." "pergunta antes de sobrescrever .nick/docs/<ID>/plan.md"
  assert_not_contains "$rendered_tl" "resumo-curto" "o nome do plano é fixo (sem <resumo-curto>)"
  # shellcheck disable=SC2016
  # Aspas simples intencionais: '${' é o texto literal buscado no output renderizado.
  assert_not_contains "$rendered_tl" '${' "nenhuma variável \${...} sobra sem substituir no output"
else
  echo "  FAIL: templates/tech_leader.md não existe"
  failures=$((failures + 1))
fi

echo
echo "== template tech_leader_jira.md: renderização via envsubst e ausência de \${JIRA_ID} =="
if [ -f "$TECH_LEADER_JIRA_TEMPLATE" ]; then
  # shellcheck disable=SC2016
  # Aspas simples intencionais: é a lista de variáveis pro envsubst expandir, não
  # queremos que o bash expanda antes (mesmo padrão dos outros templates).
  rendered_tl_jira="$(STACK_BLOCK_TL=" especialista em stack de exemplo." SENTRY_BLOCK_TL="[bloco de sentry de exemplo]" TECH_LEADER_PLAN_RULES_BLOCK="[regras de exemplo]" JIRA_LINK="https://jira.example.com/browse/SC-777" DESCRIPTION="contexto extra de exemplo" envsubst '$STACK_BLOCK_TL $SENTRY_BLOCK_TL $TECH_LEADER_PLAN_RULES_BLOCK $JIRA_LINK $DESCRIPTION' < "$TECH_LEADER_JIRA_TEMPLATE")"
  assert_contains "$rendered_tl_jira" "https://jira.example.com/browse/SC-777" "JIRA_LINK de exemplo aparece literalmente no output"
  assert_contains "$rendered_tl_jira" "contexto extra de exemplo" "DESCRIPTION de exemplo aparece literalmente no output"
  assert_contains "$rendered_tl_jira" "[regras de exemplo]" "TECH_LEADER_PLAN_RULES_BLOCK de exemplo aparece literalmente no output"
  assert_contains "$rendered_tl_jira" "monte o plano de ação em .nick/docs/<ID-do-ticket>/plan.md
— troque <ID-do-ticket> pelo ID do Jira que você acabou de buscar (ex: SC-123)." "o plano vai em .nick/docs/<ID-do-ticket>/plan.md, com o ID buscado"
  assert_contains "$rendered_tl_jira" "Se já existir o arquivo .nick/docs/<ID-do-ticket>/plan.md para o ID buscado, pergunte antes" "pergunta antes de sobrescrever .nick/docs/<ID-do-ticket>/plan.md"
  assert_not_contains "$rendered_tl_jira" "resumo-curto" "o nome do plano é fixo (sem <resumo-curto>)"
  # shellcheck disable=SC2016
  # Aspas simples intencionais: '${' é o texto literal buscado no output renderizado.
  assert_not_contains "$rendered_tl_jira" '${' "nenhuma variável \${...} sobra sem substituir no output"

  template_src="$(cat "$TECH_LEADER_JIRA_TEMPLATE")"
  # shellcheck disable=SC2016
  # Aspas simples intencionais: '${JIRA_ID}' é a string literal buscada no código-fonte
  # do template — JIRA_ID não é passado pelo script pra este TYPE (fica vazio), então
  # usá-la aqui quebraria o nome do arquivo do plano silenciosamente.
  assert_not_contains "$template_src" '${JIRA_ID}' "template não referencia \${JIRA_ID} (ficaria vazio, script não passa JIRA_ID pra este TYPE)"
else
  echo "  FAIL: templates/tech_leader_jira.md não existe"
  failures=$((failures + 1))
fi

echo
echo "== jira_id_valid: o ID do Jira vira nome de pasta (.nick/docs/<ID>/), então não pode ter /, .., espaço nem controle =="
# jira_id_check <id>: imprime "aceito" ou "recusado" (e "|com saída" se a função imprimiu algo).
jira_id_check() {
  local quoted
  printf -v quoted '%q' "$1"
  timeout 2 bash -c "source '$LOADER_SH'; t_out=\"\$(jira_id_valid $quoted 2>&1)\" && t_res=aceito || t_res=recusado; [ -z \"\$t_out\" ] || t_res=\"\$t_res|com saída\"; printf '%s' \"\$t_res\"" 2>/dev/null || true
}
# A casca nick (Rust) duplica esta regra: nick/src/tickets.rs, testes jira_id_valid_*. Mantenha
# as duas listas de casos iguais (o teste diferencial de lá roda esta função em cada caso).
for jira_ok in SC-123 24 ABC_1 v1.2; do
  assert_eq "aceito" "$(jira_id_check "$jira_ok")" "jira_id_valid aceita '$jira_ok', sem saída"
done
for jira_bad in . .. a/b ../x a..b "a b" $'a\tb' $'a\x01b' $'a\x7fb' /abs; do
  assert_eq "recusado" "$(jira_id_check "$jira_bad")" "jira_id_valid recusa $(printf '%q' "$jira_bad"), sem saída"
done
jira_bad_lc="$(LC_ALL=C timeout 2 bash -c "source '$LOADER_SH'; jira_id_valid 'SÃO-1' && echo aceito || echo recusado" 2>/dev/null || true)"
assert_eq "aceito" "$jira_bad_lc" "jira_id_valid aceita acento sob LC_ALL=C ([:cntrl:], não [:print:])"

echo
echo "== docs/plans/: nenhum template nem o prompt.sh (fora de warn_legacy_plan) cita mais o lugar antigo =="
assert_eq "" "$(grep -rnF 'docs/plans' "$TEMPLATES_DIR" || true)" "nenhum template cita docs/plans/"
assert_eq "" "$(sed '/^# warn_legacy_plan:/,/^}/d' "$PROMPT_SH" | grep -nF 'docs/plans' || true)" "prompt.sh só cita docs/plans/ dentro de warn_legacy_plan (comentário e corpo)"
assert_contains "$(sed -n '/^# warn_legacy_plan:/,/^}/p' "$PROMPT_SH")" "docs/plans" "controle: o recorte de warn_legacy_plan tem o docs/plans/ (a exclusão acima é dele)"
assert_eq "" "$(grep -nF 'se houver mais de um arquivo nesse padrão' "$TEMPLATES_DIR/review.md" || true)" "review.md não fala mais de glob do plano"
for prints_tpl in development review; do
  # shellcheck disable=SC2016
  # Aspas simples intencionais: '${JIRA_ID}' é o texto literal buscado no fonte do template.
  assert_contains "$(cat "$TEMPLATES_DIR/$prints_tpl.md")" 'Salve os prints de validação deste ticket (e outros artefatos que comprovem o trabalho) em .nick/docs/${JIRA_ID}/.' "$prints_tpl.md manda salvar os prints em .nick/docs/\${JIRA_ID}/"
done

echo
echo "== warn_legacy_plan: avisa no stderr de um plano em docs/plans/ quando .nick/docs/<ID>/plan.md não existe =="
legacy_plan_dir="$TEST_TMP/legacy_plan"
# run_legacy_plan <case>: com o cwd em <case> e JIRA_ID=SC-1, roda warn_legacy_plan, com o stdout
# em <case>.out e o stderr em <case>.err. Imprime o código de saída.
run_legacy_plan() {
  local rc=0
  (cd "$legacy_plan_dir/$1" && timeout 2 bash -c "source '$LOADER_SH'; JIRA_ID='SC-1'; warn_legacy_plan" \
    > "$legacy_plan_dir/$1.out" 2> "$legacy_plan_dir/$1.err") || rc=$?
  printf '%s' "$rc"
}
legacy_plan_warning() {
  printf '%s' "Aviso: .nick/docs/SC-1/plan.md não existe, mas há um plano no lugar antigo: $1 — para usá-lo, informe esse caminho na pergunta abaixo."
}
mkdir -p "$legacy_plan_dir/old/docs/plans" "$legacy_plan_dir/new/docs/plans" "$legacy_plan_dir/new/.nick/docs/SC-1" "$legacy_plan_dir/none" "$legacy_plan_dir/other/docs/plans"
: > "$legacy_plan_dir/old/docs/plans/SC-1_algo.md"
: > "$legacy_plan_dir/old/docs/plans/SC-1_review.md"
: > "$legacy_plan_dir/new/docs/plans/SC-1_algo.md"
: > "$legacy_plan_dir/new/.nick/docs/SC-1/plan.md"
: > "$legacy_plan_dir/other/docs/plans/SC-10_x.md"
assert_eq "0" "$(run_legacy_plan old)" "com docs/plans/SC-1_algo.md: warn_legacy_plan retorna 0"
assert_eq "$(legacy_plan_warning docs/plans/SC-1_algo.md)" "$(cat "$legacy_plan_dir/old.err" 2> /dev/null || true)" "com docs/plans/SC-1_algo.md e sem .nick/docs/SC-1/plan.md, o stderr traz só o aviso exato (sem o _review.md)"
assert_eq "" "$(cat "$legacy_plan_dir/old.out" 2> /dev/null || echo 'sem stdout gravado')" "com docs/plans/SC-1_algo.md: nada no stdout"
for legacy_plan_case in new none other; do
  assert_eq "0" "$(run_legacy_plan "$legacy_plan_case")" "caso $legacy_plan_case: warn_legacy_plan retorna 0"
  assert_eq "" "$(cat "$legacy_plan_dir/$legacy_plan_case.err" 2> /dev/null || echo 'sem stderr gravado')" "caso $legacy_plan_case: nenhum aviso"
done
assert_eq "true" "$([ -e "$legacy_plan_dir/old/docs/plans/SC-1_algo.md" ] && [ ! -e "$legacy_plan_dir/old/.nick" ] && echo true || echo false)" "warn_legacy_plan não migra nada (o plano antigo fica, .nick/ não é criada)"

echo
echo
echo "== template po_sentry.md: renderização via envsubst e conjunto exato de variáveis =="
PO_SENTRY_TEMPLATE="$SCRIPT_DIR/../templates/po_sentry.md"
if [ -f "$PO_SENTRY_TEMPLATE" ]; then
  # shellcheck disable=SC2016
  # Aspas simples intencionais: é a lista de variáveis pro envsubst expandir, não
  # queremos que o bash expanda antes (mesmo padrão dos outros templates).
  rendered_po_sentry="$(PO_VALIDATION_BLOCK="[validação de exemplo]" PO_TICKET_FORMAT_BLOCK="[formato de exemplo]" SENTRY_LINK="$sentry_link" DESCRIPTION="descrição extra de exemplo" envsubst '$PO_VALIDATION_BLOCK $PO_TICKET_FORMAT_BLOCK $SENTRY_LINK $DESCRIPTION' < "$PO_SENTRY_TEMPLATE")"
  assert_contains "$rendered_po_sentry" "$sentry_link" "SENTRY_LINK de exemplo aparece literalmente no output"
  assert_contains "$rendered_po_sentry" "descrição extra de exemplo" "DESCRIPTION de exemplo aparece literalmente no output"
  assert_contains "$rendered_po_sentry" "[validação de exemplo]" "PO_VALIDATION_BLOCK de exemplo aparece literalmente no output"
  assert_contains "$rendered_po_sentry" "[formato de exemplo]" "PO_TICKET_FORMAT_BLOCK de exemplo aparece literalmente no output"
  # shellcheck disable=SC2016
  # Aspas simples intencionais: '${' é o texto literal buscado no output renderizado.
  assert_not_contains "$rendered_po_sentry" '${' "nenhuma variável \${...} sobra sem substituir no output"

  # Uma variável que ask_questions_po_sentry não preenche (ex: TITLE) passaria no teste de
  # consistência genérico, mas seria substituída silenciosamente por vazio neste TYPE.
  assert_eq "DESCRIPTION PO_TICKET_FORMAT_BLOCK PO_VALIDATION_BLOCK SENTRY_LINK" "$(template_vars "$PO_SENTRY_TEMPLATE")" "po_sentry.md referencia exatamente as variáveis preenchidas pra esse TYPE"

  po_sentry_src="$(cat "$PO_SENTRY_TEMPLATE")"
  assert_not_contains "$po_sentry_src" "Considere o pedido válido quando" "po_sentry.md não duplica os critérios de validade (vêm de PO_VALIDATION_BLOCK)"
  assert_not_contains "$po_sentry_src" "## Critérios de aceite" "po_sentry.md não duplica o formato do ticket (vem de PO_TICKET_FORMAT_BLOCK)"
else
  echo "  FAIL: templates/po_sentry.md não existe"
  failures=$((failures + 1))
fi

echo
echo "== render_prompt: po_sentry de ponta a ponta (configuração, blocos, export, envsubst e prompt renderizado) =="
e2e_sentry_dir="$TEST_TMP/render_e2e_po_sentry"
e2e_sentry_rc="$(run_render "$e2e_sentry_dir" 'SENTRY_ENABLED="true"' po_sentry "SENTRY_LINK='$sentry_link'; DESCRIPTION=''")"
e2e_sentry_output="$(cat "$e2e_sentry_dir/logs/po_sentry.md" 2> /dev/null || true)"
assert_eq "0" "$e2e_sentry_rc" "po_sentry: a montagem termina com código 0"
assert_contains "$e2e_sentry_output" "Link do issue no Sentry: $sentry_link" "prompt renderizado contém o link informado"
assert_contains "$e2e_sentry_output" "## Critérios de aceite" "prompt renderizado contém o formato do ticket (PO_TICKET_FORMAT_BLOCK)"
assert_contains "$e2e_sentry_output" "link de erro externo" "prompt renderizado contém a referência a link de erro externo (SENTRY_BLOCK_PO)"
# shellcheck disable=SC2016
# Aspas simples intencionais: '${' é o texto literal buscado no output renderizado.
assert_not_contains "$e2e_sentry_output" '${' "nenhuma variável \${...} sobra sem substituir no prompt"

echo
echo "== render_prompt: po de ponta a ponta com SENTRY_ENABLED=\"true\" (título + descrição longa, sem link) =="
e2e_po_dir="$TEST_TMP/render_e2e_po"
e2e_po_rc="$(run_render "$e2e_po_dir" 'SENTRY_ENABLED="true"' po "TITLE='Título de teste'; DESCRIPTION='$fake_editor_text'")"
e2e_po_output="$(cat "$e2e_po_dir/logs/po.md" 2> /dev/null || true)"
assert_eq "0" "$e2e_po_rc" "po: a montagem termina com código 0"
assert_contains "$e2e_po_output" "Título do pedido: Título de teste" "prompt renderizado contém o título"
assert_contains "$e2e_po_output" "Descrição do pedido: $fake_editor_text" "prompt renderizado contém a descrição longa"
# shellcheck disable=SC2016
# Aspas simples intencionais: '${' é o texto literal buscado no output renderizado.
assert_not_contains "$e2e_po_output" '${' "nenhuma variável \${...} sobra sem substituir no prompt"

echo
echo "== po.md e prompt.sh: sem EXTRA/SENTRY_LINE_EXTRA =="
assert_eq "DESCRIPTION PO_TICKET_FORMAT_BLOCK PO_VALIDATION_BLOCK TITLE" "$(template_vars "$TEMPLATES_DIR/po.md")" "po.md referencia exatamente as variáveis preenchidas pra esse TYPE"
# -w não casa STACK_DESCRIPTION_EXTRA (o _ conta como caractere de palavra).
extra_lines="$(grep -nwE 'EXTRA|SENTRY_LINE_EXTRA' "$PROMPT_SH" "$TEMPLATES_DIR"/*.md || true)"
assert_eq "" "$extra_lines" "nenhuma referência a EXTRA/SENTRY_LINE_EXTRA no prompt.sh nem nos templates"

echo
echo "== build_sentry_blocks: SENTRY_BLOCK_PO só referencia o link (MCP e fallback vivem em po_sentry.md) =="
sentry_block_po="$(timeout 2 bash -c "source '$LOADER_SH'; SENTRY_ENABLED=true; build_sentry_blocks; printf '%s' \"\$SENTRY_BLOCK_PO\"" 2>/dev/null || true)"
assert_contains "$sentry_block_po" "link de erro externo, referencie-o" "com SENTRY_ENABLED=true, SENTRY_BLOCK_PO instrui a referenciar o link de erro externo"
assert_not_contains "$sentry_block_po" "MCP" "SENTRY_BLOCK_PO não fala de MCP"
assert_not_contains "$sentry_block_po" "traceback" "SENTRY_BLOCK_PO não fala de traceback"

# po_validation_block_exact <setup>: PO_VALIDATION_BLOCK real, montado na mesma ordem de
# build_prompt_blocks e seguido do marcador <FIM> — o $(...) de quem chama apagaria o \n final que o
# bloco tem quando SENTRY_BLOCK_PO é vazio, e a comparação exata precisa dele.
po_validation_block_exact() {
  local setup="$1"
  timeout 2 bash -c "source '$LOADER_SH'; $setup; build_sentry_blocks; build_permission_blocks; build_production_blocks; build_po_blocks; printf '%s<FIM>' \"\$PO_VALIDATION_BLOCK\"" 2>/dev/null || true
}

# po_validation_block <setup>: o mesmo bloco, sem o marcador. Reusa
# po_validation_block_exact pra ordem dos build_* ficar num lugar só.
po_validation_block() {
  local setup="$1" out
  out="$(po_validation_block_exact "$setup")"
  printf '%s' "${out%<FIM>}"
}
po_validation_sentry="$(po_validation_block "SENTRY_ENABLED=true")"
for po_shared_tpl in po_discussion po_jira; do
  # shellcheck disable=SC2016
  # Aspas simples intencionais: é a lista de variáveis pro envsubst expandir, não
  # queremos que o bash expanda antes (mesmo padrão dos outros templates).
  rendered_po_shared="$(PO_VALIDATION_BLOCK="$po_validation_sentry" PO_TICKET_FORMAT_BLOCK="[formato de exemplo]" TITLE="assunto de exemplo" JIRA_LINK="https://jira.example.com/browse/SC-999" DESCRIPTION="descrição de exemplo" envsubst '$PO_VALIDATION_BLOCK $PO_TICKET_FORMAT_BLOCK $TITLE $JIRA_LINK $DESCRIPTION' < "$SCRIPT_DIR/../templates/$po_shared_tpl.md")"
  assert_contains "$rendered_po_shared" "link de erro externo" "$po_shared_tpl.md com SENTRY_ENABLED=true continua instruindo a referenciar link de erro externo"
  assert_not_contains "$rendered_po_shared" "traceback" "$po_shared_tpl.md com SENTRY_ENABLED=true não recebe o fallback de traceback"
done
assert_not_contains "$(po_validation_block "SENTRY_ENABLED=false")" "Sentry" "com SENTRY_ENABLED=false, PO_VALIDATION_BLOCK não menciona Sentry"

echo
echo "== build_production_blocks: PRODUCTION_ENABLED liga a pergunta de impacto em produção no PO_VALIDATION_BLOCK =="
# Referência fixa: com a chave ligada, o bloco é byte a byte o texto de antes da flag.
po_validation_expected_all_on='Considere o pedido válido quando, ao mesmo tempo:
- resolve um problema real de usuário ou de negócio;
- está dentro do propósito/escopo atual do sistema;
- o esforço e o risco envolvidos parecem proporcionais ao benefício.

Se faltar informação essencial para decidir (pedido vago, sem contexto suficiente),
pergunte antes de concluir — não presuma.

Análise obrigatória, independente do resultado:
- É necessário adicionar uma nova permissão para esse fluxo?
- Existe impacto em produção?
- Quais são os impactos negativos possíveis?
- Se o pedido tiver relação com Sentry ou outro link de erro externo, referencie-o no
  ticket (ou na explicação de rejeição, se for o caso).<FIM>'
assert_eq "$po_validation_expected_all_on" "$(po_validation_block_exact "PERMISSION_ENABLED=true; SENTRY_ENABLED=true; PRODUCTION_ENABLED=true")" "PRODUCTION_ENABLED=true com permissão e Sentry ligados: bloco idêntico ao texto de antes da flag"

po_validation_expected_only_production='Considere o pedido válido quando, ao mesmo tempo:
- resolve um problema real de usuário ou de negócio;
- está dentro do propósito/escopo atual do sistema;
- o esforço e o risco envolvidos parecem proporcionais ao benefício.

Se faltar informação essencial para decidir (pedido vago, sem contexto suficiente),
pergunte antes de concluir — não presuma.

Análise obrigatória, independente do resultado:
- Existe impacto em produção?
- Quais são os impactos negativos possíveis?
<FIM>'
assert_eq "$po_validation_expected_only_production" "$(po_validation_block_exact "PERMISSION_ENABLED=; SENTRY_ENABLED=; PRODUCTION_ENABLED=true")" "PRODUCTION_ENABLED=true com permissão e Sentry desligados: bloco idêntico ao texto de antes da flag (inclusive o \\n final)"

# Desligar só tira a linha, nas quatro combinações de permissão/Sentry. As aspas em
# "$production_line" tornam o padrão literal (sem elas, o ? seria curinga).
production_line=$'\n- Existe impacto em produção?'
for po_combo_permission in "" true; do
  for po_combo_sentry in "" true; do
    po_combo="PERMISSION_ENABLED=$po_combo_permission; SENTRY_ENABLED=$po_combo_sentry"
    po_combo_label="PERMISSION_ENABLED='$po_combo_permission', SENTRY_ENABLED='$po_combo_sentry'"
    po_block_on="$(po_validation_block_exact "$po_combo; PRODUCTION_ENABLED=true")"
    po_block_off="$(po_validation_block_exact "$po_combo; PRODUCTION_ENABLED=false")"
    assert_eq "${po_block_on/"$production_line"/}" "$po_block_off" "$po_combo_label: desligar PRODUCTION_ENABLED só remove a linha da pergunta, sem deixar linha em branco"
    assert_contains "$po_block_on" "$production_line" "$po_combo_label: com PRODUCTION_ENABLED=true, o bloco tem a linha da pergunta de impacto em produção"
    assert_not_contains "$po_block_off" "Existe impacto em produção?" "$po_combo_label: com PRODUCTION_ENABLED=false, o bloco não tem a pergunta de impacto em produção"
    assert_contains "$po_block_off" "- Quais são os impactos negativos possíveis?" "$po_combo_label: com PRODUCTION_ENABLED=false, a pergunta de impactos negativos continua"
  done
done

# Só "true" (exato, minúsculo) liga. Conferir a pergunta de impactos negativos impede que um
# bloco vazio (helper que morreu) passe por "não tem a pergunta".
for production_value in "" false TRUE sim 1; do
  po_block="$(po_validation_block "PRODUCTION_ENABLED='$production_value'")"
  assert_not_contains "$po_block" "Existe impacto em produção?" "PRODUCTION_ENABLED='$production_value': o bloco não tem a pergunta de impacto em produção"
  assert_contains "$po_block" "- Quais são os impactos negativos possíveis?" "PRODUCTION_ENABLED='$production_value': o bloco continua montado"
done
po_block="$(po_validation_block ":")"
assert_not_contains "$po_block" "Existe impacto em produção?" "PRODUCTION_ENABLED com o valor global padrão: o bloco não tem a pergunta de impacto em produção"
assert_contains "$po_block" "- Quais são os impactos negativos possíveis?" "PRODUCTION_ENABLED com o valor global padrão: o bloco continua montado"

echo
echo "== render_prompt: PRODUCTION_ENABLED de ponta a ponta nos quatro pontos de entrada do PO (a configuração carregada pela ponte) =="
# check_production_e2e <type> <variant> <extra_conf_line> <answers>: roda run_render num
# case_dir próprio e confere o prompt gravado (o texto exato que o claude recebe). O
# .nick/nick.conf tem as outras chaves vazias (config_keys_blank), depois a <extra_conf_line>
# (que vence o valor vazio da mesma chave) e, fora da variante sem_linha,
# PRODUCTION_ENABLED="<variant>". <variant> é true, false, TRUE (valor inválido, que desliga com
# aviso) ou sem_linha. Os avisos são os da leitura (o binário, pela ponte), na saída do caso.
check_production_e2e() {
  local type="$1" variant="$2" extra_line="$3" answers="$4"
  local case_dir="$TEST_TMP/render_e2e_production/${type}_$variant"
  local conf_line label rc log_text output
  conf_line="$(config_keys_blank PRODUCTION_ENABLED)"
  if [ -n "$extra_line" ]; then
    conf_line="$conf_line"$'\n'"$extra_line"
  fi
  if [ "$variant" = "sem_linha" ]; then
    label="$type, .nick/nick.conf sem a linha PRODUCTION_ENABLED"
  else
    label="$type, PRODUCTION_ENABLED=\"$variant\""
    conf_line="$conf_line"$'\n'"PRODUCTION_ENABLED=\"$variant\""
  fi
  rc="$(run_render "$case_dir" "$conf_line" "$type" "$answers")"
  log_text="$(cat "$case_dir/logs/$type.md" 2> /dev/null || true)"
  output="$(cat "$case_dir/output" 2> /dev/null || true)"
  assert_eq "0" "$rc" "$label: a montagem termina com código 0"
  assert_exists "$case_dir/logs/$type.md" "$label: o prompt de $type foi gravado"
  assert_contains "$log_text" "- Quais são os impactos negativos possíveis?" "$label: o prompt tem a pergunta de impactos negativos"
  if [ "$variant" = "true" ]; then
    assert_contains "$log_text" "- Existe impacto em produção?" "$label: o prompt tem a pergunta de impacto em produção"
  else
    assert_not_contains "$log_text" "Existe impacto em produção?" "$label: o prompt não tem a pergunta de impacto em produção"
    assert_not_contains "$output" "Existe impacto em produção?" "$label: a saída (stdout+stderr) não tem a pergunta de impacto em produção"
  fi
  case "$variant" in
    sem_linha)
      assert_eq "1" "$(count_warnings "$case_dir/output")" "$label: exatamente um aviso na saída"
      assert_contains "$output" "$(missing_warning "$case_dir/cwd/.nick/nick.conf" "$production_note_line" 'PRODUCTION_ENABLED="false"')" "$label: o aviso de chave ausente mostra o .nick/nick.conf e só PRODUCTION_ENABLED"
      ;;
    TRUE)
      assert_eq "1" "$(count_warnings "$case_dir/output")" "$label: exatamente um aviso na saída"
      assert_contains "$output" "$(value_warning "$case_dir/cwd/.nick/nick.conf:$(wc -l < "$case_dir/cwd/.nick/nick.conf")" PRODUCTION_ENABLED TRUE "$production_note")" "$label: o aviso de valor mostra o .nick/nick.conf, a linha e a nota de PRODUCTION_ENABLED"
      ;;
    *)
      assert_eq "0" "$(count_warnings "$case_dir/output")" "$label: nenhum aviso na saída"
      ;;
  esac
}

# As respostas de cada TYPE, como o --render as recebe (já aparadas). O po_jira e o po_sentry
# levam a flag do ponto de entrada ligada, como no menu de antes.
for production_variant in true false TRUE sem_linha; do
  check_production_e2e po "$production_variant" "" "TITLE='Título de teste'; DESCRIPTION='$fake_editor_text'"
  check_production_e2e po_discussion "$production_variant" "" "TITLE='assunto de teste'"
  check_production_e2e po_jira "$production_variant" 'JIRA_ENABLED="true"' "JIRA_LINK='https://jira.example.com/browse/SC-14'; DESCRIPTION=''"
  check_production_e2e po_sentry "$production_variant" 'SENTRY_ENABLED="true"' "SENTRY_LINK='$sentry_link'; DESCRIPTION=''"
done

echo
echo "== render_prompt: .nick/nick.conf com todas as chaves vazias não tem a pergunta de impacto em produção =="
# O que o antigo projeto "Nenhum" provava: sem nenhum valor preenchido (todas as chaves "", e
# nenhum aviso), a pergunta de produção não entra.
none_dir="$TEST_TMP/render_e2e_production_blank"
none_rc="$(run_render "$none_dir" "$(config_keys_blank)" po_discussion "TITLE='assunto de teste'")"
none_log_text="$(cat "$none_dir/logs/po_discussion.md" 2> /dev/null || true)"
assert_eq "0" "$none_rc" "chaves vazias: a montagem termina com código 0"
assert_contains "$none_log_text" "- Quais são os impactos negativos possíveis?" "chaves vazias: o prompt tem a pergunta de impactos negativos"
assert_not_contains "$none_log_text" "Existe impacto em produção?" "chaves vazias: o prompt não tem a pergunta de impacto em produção"
assert_eq "0" "$(count_warnings "$none_dir/output")" "chaves vazias: nenhum aviso na saída"

echo
echo "== render_prompt: TDD_ENABLED de ponta a ponta nos prompts de Tech Leader, Desenvolvimento e Review (a configuração carregada pela ponte) =="
# Referências fixas dos blocos que dependem de TDD_ENABLED. Com a TDD ligada, cada uma é o
# texto de antes da flag (o de Tech Leader, com o parágrafo de reaproveitamento do ticket 26).
tdd_tl_rules_on='Se faltar informação técnica essencial para montar o plano, pergunte antes de concluir —
não presuma.

'"$reuse_tl_text"'

O plano deve ser pensado para ser executado usando a metodologia TDD. Quem vai executar o
plano é um(a) desenvolvedor(a) IA em outra sessão — não é você.

O plano deve terminar com estas duas seções:
## Critérios de aceite
Se o ticket já trouxer critérios de aceite na descrição, não copie cegamente: avalie
cada um à luz do plano técnico. Se algum não fizer mais sentido, remova e explique o
porquê; se faltar algo que o plano exige, adicione. Essa seção é obrigatória — a etapa
de review usa ela para validar o trabalho feito.
## Habilidades necessárias
As habilidades que o(a) desenvolvedor(a) precisa para executar o serviço.'
tdd_dev_block_on='Siga a metodologia TDD e garanta que todos os critérios de aceite do plano sejam
atendidos.

Antes de finalizar, rode a suíte completa de testes (não só os novos) e confirme que
passam.

No final, traga um resumo do que foi feito, incluindo os testes criados/alterados.'
tdd_review_block_on='Isso
inclui, no mínimo: rodar a suíte de testes e confirmar que passam, e validar se os
critérios de aceite do plano foram cumpridos.'
# Com TDD_ENABLED="false": nenhum menciona TDD, e cada critério de aceite é verificado pela
# forma descrita no plano.
tdd_tl_rules_off='Se faltar informação técnica essencial para montar o plano, pergunte antes de concluir —
não presuma.

'"$reuse_tl_text"'

Quem vai executar o plano é um(a) desenvolvedor(a) IA em outra sessão — não é você. O
plano não deve exigir testes automatizados nem planejar infraestrutura de testes que o
ticket não peça.

O plano deve terminar com estas duas seções:
## Critérios de aceite
Se o ticket já trouxer critérios de aceite na descrição, não copie cegamente: avalie
cada um à luz do plano técnico. Se algum não fizer mais sentido, remova e explique o
porquê; se faltar algo que o plano exige, adicione. Essa seção é obrigatória — a etapa
de review usa ela para validar o trabalho feito.
Para cada critério, diga como ele será verificado (por exemplo, verificação manual ou
visual, com o passo a passo) — é por essa descrição que o review vai validá-lo.
## Habilidades necessárias
As habilidades que o(a) desenvolvedor(a) precisa para executar o serviço.'
tdd_dev_block_off='Garanta que todos os critérios de aceite do plano sejam atendidos, verificando cada um
pela forma descrita no plano.

Antes de finalizar, se o projeto tiver uma suíte de testes automatizados, rode-a completa
e confirme que passa. Se não tiver, não crie testes nem infraestrutura de testes que o
plano não peça.

No final, traga um resumo do que foi feito e, para cada critério de aceite, como ele foi
verificado.'
tdd_review_block_off='Isso
inclui, no mínimo: rodar a suíte de testes, se o projeto tiver uma, e confirmar que
passam; e validar cada critério de aceite do plano pela forma de verificação descrita
nele.'

# Referências fixas do prompt completo de cada TYPE com a TDD ligada, com as entradas de
# check_tdd_e2e e STACK_DESCRIPTION vazia (os blocos de stack viram "."). Terminam no
# marcador <FIM>, como po_validation_expected_all_on: o $(...) apagaria o \n final do log.
# São lidas por indireção (tdd_ref_<type>_on), por isso o SC2034 desligado em cada uma.
# shellcheck disable=SC2034
tdd_ref_tech_leader_on='Você é o tech leader Senior da empresa.

Você recebeu um ticket do Jira com as informações abaixo. Analise-o e monte o plano de
ação em .nick/docs/SC-20/plan.md.

'"$tdd_tl_rules_on"'



Se já existir o arquivo .nick/docs/SC-20/plan.md, pergunte antes de sobrescrever.

---
DADOS DE ENTRADA
ID Jira: SC-20
Título: Título de teste
Descrição: '"$fake_editor_text"'
<FIM>'
# A última linha de tech_leader_jira termina em ": " (contexto extra vazio); o espaço vem
# concatenado pra não deixar espaço no fim de linha neste arquivo. As crases de `auto_scrum`
# são texto literal do template, não substituição de comando (SC2016).
# shellcheck disable=SC2016
tdd_ref_tech_leader_jira_on='Você é o tech leader Senior da empresa.

Você recebeu o link de um ticket do Jira que já existe — o pedido não precisa ser
retranscrito à mão.

Antes de montar o plano, busque o ticket via MCP do Jira do projeto alvo, a partir do
link informado: título, ID, descrição e anexos de imagem. Visualize os anexos de imagem
encontrados e considere o conteúdo deles no plano técnico (ex: diagrama de arquitetura,
print de comportamento esperado). Anexos de vídeo estão fora de escopo — não busque nem
trate anexos de vídeo, mesmo que existam no ticket.

Se a busca falhar por qualquer motivo (link inválido, ticket não encontrado, MCP
indisponível ou não configurado neste projeto), avise o analista e peça que ele resolva
o link/acesso antes de continuar. Se não for possível resolver, encerre esse fluxo e
oriente o analista a recomeçar pela opção "Tech Leader - Criar plano" no menu do
`auto_scrum`, digitando ID, título e descrição diretamente por lá — não continue esta
conversa tentando coletar esses dados aqui.

Com o ticket em mãos, analise-o e monte o plano de ação em .nick/docs/<ID-do-ticket>/plan.md
— troque <ID-do-ticket> pelo ID do Jira que você acabou de buscar (ex: SC-123).

'"$tdd_tl_rules_on"'



Se já existir o arquivo .nick/docs/<ID-do-ticket>/plan.md para o ID buscado, pergunte antes
de sobrescrever.

---
DADOS DE ENTRADA
Link do ticket no Jira: https://jira.example.com/browse/SC-20
Contexto extra (opcional, complementa o ticket buscado):'" "'
<FIM>'
# shellcheck disable=SC2034
tdd_ref_development_on='Você é desenvolvedor(a) Senior.

Foi te atribuído o serviço descrito em .nick/docs/SC-20/plan.md. Se o plano tiver alguma
ambiguidade ou faltar informação técnica pra implementar, pergunte antes de prosseguir
— não presuma.

'"$reuse_dev_text"'

Confirme que está na branch SC-20 antes de começar; se não estiver, avise antes de
prosseguir.
'"$tdd_dev_block_on"'

Salve os prints de validação deste ticket (e outros artefatos que comprovem o trabalho) em .nick/docs/SC-20/.

Não faça git add, git commit ou git push sem a minha autorização expressa.

Faça só isso e espere novos comandos.
<FIM>'
# shellcheck disable=SC2034
tdd_ref_review_on='Você é desenvolvedor(a) Senior.

Foi te atribuído o serviço de revisar o trabalho feito na branch SC-20. Confirme
que está nessa branch antes de revisar; se não estiver, avise antes de prosseguir.

O plano do trabalho está em .nick/docs/SC-20/plan.md.

Faça um review de código completo, com o mesmo rigor que um(a) senior aplicaria —
estilo, performance (ex.: N+1), legibilidade, segurança, o que mais for relevante. '"$tdd_review_block_on"'

'"$reuse_review_text"'

Liste claramente os problemas encontrados (se houver), com sugestão de correção — não
corrija o código você mesmo, quem aplica a correção é o(a) desenvolvedor(a) numa
próxima rodada. Se estiver tudo certo, diga explicitamente que está aprovado.

Salve os prints de validação deste ticket (e outros artefatos que comprovem o trabalho) em .nick/docs/SC-20/.

Grave esse resultado (aprovado, ou a lista de problemas com sugestão de correção) em
.nick/docs/SC-20/review.md, sobrescrevendo se já existir.
<FIM>'

# Referências fixas do prompt completo com TDD_ENABLED="false": as de antes da flag com os
# trechos de TDD trocados pelos textos desligados (os dois blocos _TL entram juntos, dentro
# de TECH_LEADER_PLAN_RULES_BLOCK).
# shellcheck disable=SC2034
tdd_ref_tech_leader_off="${tdd_ref_tech_leader_on/"$tdd_tl_rules_on"/"$tdd_tl_rules_off"}"
# shellcheck disable=SC2034
tdd_ref_tech_leader_jira_off="${tdd_ref_tech_leader_jira_on/"$tdd_tl_rules_on"/"$tdd_tl_rules_off"}"
# shellcheck disable=SC2034
tdd_ref_development_off="${tdd_ref_development_on/"$tdd_dev_block_on"/"$tdd_dev_block_off"}"
# shellcheck disable=SC2034
tdd_ref_review_off="${tdd_ref_review_on/"$tdd_review_block_on"/"$tdd_review_block_off"}"

# Um template que referencie variável de outro TYPE passaria no teste de consistência
# genérico, mas seria substituído silenciosamente por vazio.
assert_eq "JIRA_ID PLAN_PATH STACK_BLOCK_DEV TDD_BLOCK_DEV" "$(template_vars "$SCRIPT_DIR/../templates/development.md")" "development.md referencia exatamente as variáveis preenchidas pra esse TYPE"
assert_eq "JIRA_ID PLAN_PATH REVIEW_PATH STACK_BLOCK_REVIEW TDD_BLOCK_REVIEW" "$(template_vars "$SCRIPT_DIR/../templates/review.md")" "review.md referencia exatamente as variáveis preenchidas pra esse TYPE"

# tdd_log_text <case_dir> <type>: o prompt que run_render gravou, seguido do marcador <FIM> (só
# o marcador, se não houver log). O bloco da troca que fecha todo prompt
# (exchange_expected_block, com a linha em branco antes) sai do texto: as referências fixas são
# do template, e o bloco tem o teste dele (".nick/troca").
tdd_log_text() {
  local text suffix
  text="$(cat "$1/logs/$2.md" 2> /dev/null; printf '<FIM>')"
  suffix=$'\n'"$(exchange_expected_block)"$'\n<FIM>'
  if [ "${text%"$suffix"}" != "$text" ]; then
    text="${text%"$suffix"}<FIM>"
  fi
  printf '%s' "$text"
}

# check_tdd_e2e <type> <variant> <extra_conf_line> <answers>: roda run_render num case_dir
# próprio e compara o prompt gravado (o texto exato que o claude recebe) com a referência fixa
# tdd_ref_<type>_on (ou _off, na variante false). O .nick/nick.conf tem as outras chaves vazias
# (config_keys_blank TDD_ENABLED), depois a <extra_conf_line> e, conforme <variant>: true →
# TDD_ENABLED="true"; vazio → TDD_ENABLED=""; TRUE → TDD_ENABLED="TRUE"; sem_linha → nada;
# false → TDD_ENABLED="false".
check_tdd_e2e() {
  local type="$1" variant="$2" extra_line="$3" answers="$4"
  local case_dir="$TEST_TMP/render_e2e_tdd/${type}_$variant"
  local conf_line label rc ref_var log_text phrase
  conf_line="$(config_keys_blank TDD_ENABLED)"
  if [ -n "$extra_line" ]; then
    conf_line="$conf_line"$'\n'"$extra_line"
  fi
  case "$variant" in
    true) conf_line="$conf_line"$'\n''TDD_ENABLED="true"' ;;
    vazio) conf_line="$conf_line"$'\n''TDD_ENABLED=""' ;;
    TRUE) conf_line="$conf_line"$'\n''TDD_ENABLED="TRUE"' ;;
    false) conf_line="$conf_line"$'\n''TDD_ENABLED="false"' ;;
  esac
  label="$type, TDD_ENABLED $variant"
  rc="$(run_render "$case_dir" "$conf_line" "$type" "$answers")"
  log_text="$(tdd_log_text "$case_dir" "$type")"
  assert_eq "0" "$rc" "$label: a montagem termina com código 0"
  assert_exists "$case_dir/logs/$type.md" "$label: o prompt de $type foi gravado"
  for phrase in "${reuse_key_phrases[@]}"; do
    assert_contains "$(tr '\n' ' ' <<< "$log_text")" "$phrase" "$label: o prompt contém a frase-chave do reaproveitamento \"$phrase\""
  done
  if [ "$variant" = "false" ]; then
    ref_var="tdd_ref_${type}_off"
    assert_eq "${!ref_var}" "$log_text" "$label: o prompt é idêntico à referência fixa do texto desligado"
    assert_not_contains "$log_text" "TDD" "$label: o prompt não menciona TDD"
    # shellcheck disable=SC2016
    # Aspas simples intencionais: '${' é o texto literal buscado no prompt.
    assert_not_contains "$log_text" '${' "$label: nenhuma variável \${...} sobra sem substituir no prompt"
    case "$type" in
      development)
        assert_contains "$log_text" "se o projeto tiver uma suíte de testes automatizados" "$label: só manda rodar a suíte se o projeto tiver uma"
        assert_not_contains "$log_text" "rode a suíte completa de testes (não só os novos)" "$label: não manda rodar a suíte completa incondicionalmente"
        ;;
      review)
        assert_contains "$log_text" "pela forma de verificação descrita" "$label: valida cada critério pela forma de verificação descrita no plano"
        ;;
      *)
        assert_contains "$log_text" "diga como ele será verificado" "$label: a regra de plano exige dizer como cada critério será verificado"
        ;;
    esac
  else
    ref_var="tdd_ref_${type}_on"
    assert_eq "${!ref_var}" "$log_text" "$label: o prompt é idêntico à referência fixa (o texto de antes da flag)"
  fi
  case "$variant" in
    sem_linha)
      assert_eq "1" "$(count_warnings "$case_dir/output")" "$label: exatamente um aviso na saída"
      assert_contains "$(cat "$case_dir/output" 2> /dev/null || true)" "$(missing_warning "$case_dir/cwd/.nick/nick.conf" "$tdd_note_line" 'TDD_ENABLED="true"')" "$label: o aviso de chave ausente mostra o .nick/nick.conf e só TDD_ENABLED, sugerindo \"true\""
      ;;
    TRUE)
      assert_eq "1" "$(count_warnings "$case_dir/output")" "$label: exatamente um aviso na saída"
      assert_contains "$(cat "$case_dir/output" 2> /dev/null || true)" "$(value_warning "$case_dir/cwd/.nick/nick.conf:$(wc -l < "$case_dir/cwd/.nick/nick.conf")" TDD_ENABLED TRUE "$tdd_note")" "$label: o aviso de valor mostra o .nick/nick.conf, a linha e a nota de TDD_ENABLED"
      ;;
    *)
      assert_eq "0" "$(count_warnings "$case_dir/output")" "$label: nenhum aviso na saída"
      ;;
  esac
}

# As respostas de cada TYPE, como o --render as recebe: o ID SC-20 e, no Dev e no Review, o
# plano padrão .nick/docs/SC-20/plan.md (e o REVIEW_PATH ao lado), que o bin/nick-agent calcula.
tdd_answers_tech_leader="JIRA_ID='SC-20'; TITLE='Título de teste'; DESCRIPTION='$fake_editor_text'"
tdd_answers_tech_leader_jira="JIRA_LINK='https://jira.example.com/browse/SC-20'; DESCRIPTION=''"
tdd_answers_development="JIRA_ID='SC-20'; PLAN_PATH='.nick/docs/SC-20/plan.md'"
tdd_answers_review="JIRA_ID='SC-20'; PLAN_PATH='.nick/docs/SC-20/plan.md'; REVIEW_PATH='.nick/docs/SC-20/review.md'"
for tdd_variant in true vazio TRUE sem_linha false; do
  check_tdd_e2e tech_leader "$tdd_variant" "" "$tdd_answers_tech_leader"
  check_tdd_e2e tech_leader_jira "$tdd_variant" 'JIRA_ENABLED="true"' "$tdd_answers_tech_leader_jira"
  check_tdd_e2e development "$tdd_variant" "" "$tdd_answers_development"
  check_tdd_e2e review "$tdd_variant" "" "$tdd_answers_review"
done

echo
echo "== render_prompt: .nick/nick.conf com todas as chaves vazias mantém a TDD ligada nos prompts de Tech Leader, Desenvolvimento e Review =="
# O que o antigo projeto "Nenhum" provava: com TDD_ENABLED="" (e as outras chaves vazias), a TDD
# continua ligada. Inclui o tech_leader_jira, que no menu de antes não aparecia sem Jira.
for tdd_none_type in tech_leader tech_leader_jira development review; do
  tdd_none_dir="$TEST_TMP/render_e2e_tdd_blank/$tdd_none_type"
  tdd_none_answers_var="tdd_answers_$tdd_none_type"
  tdd_none_rc="$(run_render "$tdd_none_dir" "$(config_keys_blank)" "$tdd_none_type" "${!tdd_none_answers_var}")"
  tdd_none_ref_var="tdd_ref_${tdd_none_type}_on"
  assert_eq "0" "$tdd_none_rc" "chaves vazias, $tdd_none_type: a montagem termina com código 0"
  assert_eq "${!tdd_none_ref_var}" "$(tdd_log_text "$tdd_none_dir" "$tdd_none_type")" "chaves vazias, $tdd_none_type: o prompt é idêntico à referência fixa (TDD ligada)"
  assert_eq "0" "$(count_warnings "$tdd_none_dir/output")" "chaves vazias, $tdd_none_type: nenhum aviso na saída"
done

echo
echo "== reaproveitamento: o parágrafo de cada papel é o mesmo com e sem STACK_DESCRIPTION, com a TDD ligada e desligada =="
# A STACK_DESCRIPTION preenchida não pode citar "TDD": a variante false de check_tdd_e2e cobra
# que o prompt não menciona TDD.
reuse_case=0
for reuse_stack in "" "stack de exemplo"; do
  for reuse_tdd in true false; do
    for reuse_check in "tech_leader|$reuse_tl_text" "tech_leader_jira|$reuse_tl_text" "development|$reuse_dev_text" "review|$reuse_review_text"; do
      reuse_type="${reuse_check%%|*}"
      reuse_case=$((reuse_case + 1))
      reuse_answers_var="tdd_answers_$reuse_type"
      run_render "$TEST_TMP/reuse/$reuse_case" "$(config_keys_blank STACK_DESCRIPTION | grep -v '^TDD_ENABLED=')"$'\n'"STACK_DESCRIPTION=\"$reuse_stack\""$'\n'"TDD_ENABLED=\"$reuse_tdd\"" "$reuse_type" "${!reuse_answers_var}" > /dev/null
      reuse_text="$(cat "$TEST_TMP/reuse/$reuse_case/logs/$reuse_type.md" 2> /dev/null || true)"
      assert_contains "$reuse_text" "${reuse_check#*|}" "$reuse_type, STACK_DESCRIPTION \"$reuse_stack\", TDD_ENABLED \"$reuse_tdd\": o prompt traz o parágrafo de reaproveitamento exato do papel"
    done
  done
done

echo
echo "== reaproveitamento: os prompts do PO não ganham a regra (templates po*.md e blocos de build_po_blocks) =="
for reuse_po_tpl in "$TEMPLATES_DIR"/po*.md; do
  for reuse_po_word in "reaproveit" "abstração comum"; do
    assert_not_contains "$(cat "$reuse_po_tpl")" "$reuse_po_word" "$(basename "$reuse_po_tpl") não menciona \"$reuse_po_word\""
  done
done
# Com as flags do PO ligadas, os blocos trazem todo o texto que podem embutir.
for reuse_po_block in PO_VALIDATION_BLOCK PO_TICKET_FORMAT_BLOCK; do
  reuse_po_text="$(timeout 2 bash -c "source '$LOADER_SH'; SENTRY_ENABLED='true'; PERMISSION_ENABLED='true'; PRODUCTION_ENABLED='true'; build_sentry_blocks; build_permission_blocks; build_production_blocks; build_po_blocks; printf '%s<FIM>' \"\$$reuse_po_block\"" 2> /dev/null || true)"
  assert_contains "$reuse_po_text" "<FIM>" "$reuse_po_block foi montado (amostra válida)"
  for reuse_po_word in "reaproveit" "abstração comum"; do
    assert_not_contains "$reuse_po_text" "$reuse_po_word" "$reuse_po_block não menciona \"$reuse_po_word\""
  done
done

echo
echo "== build_tdd_blocks: só TDD_ENABLED=\"false\" exato desliga a TDD nos blocos de Tech Leader, Desenvolvimento e Review =="
# tdd_block_exact <setup> <variável>: num bash separado, dá source, roda <setup>, monta os blocos na
# ordem do build_prompt_blocks (build_tdd_blocks antes de build_tech_leader_blocks, que embute os
# blocos _TL) e imprime <variável> seguida do marcador <FIM>.
tdd_block_exact() {
  local setup="$1" var="$2"
  timeout 2 bash -c "source '$LOADER_SH'; $setup; build_tdd_blocks; build_tech_leader_blocks; printf '%s<FIM>' \"\${$var}\"" 2>/dev/null || true
}

# Qualquer valor diferente de "false" exato (inclusive o valor global padrão, que é o caso
# o vazio) mantém os três blocos idênticos ao texto de antes da flag.
for tdd_value_setup in "TDD_ENABLED='true'" "TDD_ENABLED=''" "TDD_ENABLED='TRUE'" "TDD_ENABLED='True'" "TDD_ENABLED='sim'" "TDD_ENABLED=' false'" "TDD_ENABLED='FALSE'" ":"; do
  tdd_value_label="$tdd_value_setup"
  if [ "$tdd_value_setup" = ":" ]; then
    tdd_value_label="TDD_ENABLED com o valor global padrão"
  fi
  assert_eq "$tdd_tl_rules_on<FIM>" "$(tdd_block_exact "$tdd_value_setup" TECH_LEADER_PLAN_RULES_BLOCK)" "$tdd_value_label: TECH_LEADER_PLAN_RULES_BLOCK idêntico ao texto de antes da flag"
  assert_eq "$tdd_dev_block_on<FIM>" "$(tdd_block_exact "$tdd_value_setup" TDD_BLOCK_DEV)" "$tdd_value_label: TDD_BLOCK_DEV é o texto ligado"
  assert_eq "$tdd_review_block_on<FIM>" "$(tdd_block_exact "$tdd_value_setup" TDD_BLOCK_REVIEW)" "$tdd_value_label: TDD_BLOCK_REVIEW é o texto ligado"
done

for tdd_off_check in "TECH_LEADER_PLAN_RULES_BLOCK|$tdd_tl_rules_off" "TDD_BLOCK_DEV|$tdd_dev_block_off" "TDD_BLOCK_REVIEW|$tdd_review_block_off"; do
  tdd_off_var="${tdd_off_check%%|*}"
  tdd_off_block="$(tdd_block_exact "TDD_ENABLED='false'" "$tdd_off_var")"
  assert_eq "${tdd_off_check#*|}<FIM>" "$tdd_off_block" "TDD_ENABLED=\"false\": $tdd_off_var idêntico à referência fixa do texto desligado"
  assert_not_contains "$tdd_off_block" "TDD" "TDD_ENABLED=\"false\": $tdd_off_var não menciona TDD"
  assert_not_contains "$tdd_off_block" $'\n\n\n' "TDD_ENABLED=\"false\": $tdd_off_var não deixa linha em branco sobrando"
  # shellcheck disable=SC2016
  # Aspas simples intencionais: '${' é o texto literal buscado no bloco.
  assert_not_contains "$tdd_off_block" '${' "TDD_ENABLED=\"false\": $tdd_off_var não tem \${...} literal"
done

echo
echo "== consistência: variáveis dos templates = lista do envsubst = lista do export =="
# Variável de template fora do envsubst sobra como \${...} literal no prompt; variável no
# envsubst/export sem uso em template é código morto; export e envsubst divergentes fazem o
# valor não chegar ao envsubst. Os três conjuntos saem ordenados, um por linha.
# shellcheck disable=SC2016
# Aspas simples intencionais: '${}' é a lista de caracteres pro tr apagar, não expansão.
vars_templates="$(grep -ohE '\$\{?[A-Za-z_][A-Za-z0-9_]*\}?' "$SCRIPT_DIR"/../templates/*.md | tr -d '${}' | LC_ALL=C sort -u)"
vars_envsubst="$(grep -F "envsubst '" "$PROMPT_SH" | grep -oE '\$[A-Za-z_][A-Za-z0-9_]*' | tr -d '$' | LC_ALL=C sort -u)"
# Do "  export" até a primeira linha que não termina em "\" (inclusive a própria linha do
# export, se ela for única). Não usa grep -A3: com um export mais curto, pegaria linhas
# seguintes do render_prompt.
vars_export="$(awk '/^  export /{found=1} found{print} found && !/\\$/{exit}' "$PROMPT_SH" | grep -oE '[A-Za-z_][A-Za-z0-9_]*' | grep -E '^[A-Z_][A-Z0-9_]*$' | LC_ALL=C sort -u)"
assert_eq "$vars_templates" "$vars_envsubst" "variáveis usadas nos templates são exatamente as da lista do envsubst"
assert_eq "$vars_envsubst" "$vars_export" "lista do envsubst é exatamente a lista do export"

echo
echo "== prompt.sh: a montagem do prompt, carregada com source (NS-35) =="
assert_eq "# shellcheck shell=bash" "$(head -n 1 "$PROMPT_SH" 2> /dev/null || true)" "a 1ª linha do prompt.sh é '# shellcheck shell=bash' (sem shebang)"
assert_eq "false" "$([ -x "$PROMPT_SH" ] && echo true || echo false)" "prompt.sh não tem bit de execução"
prompt_code="$(grep -vE '^[[:space:]]*#' "$PROMPT_SH" 2> /dev/null || true)"
assert_eq "" "$(grep -nE '(^|[[:space:];&|(])(exit|source|eval)([[:space:];)]|$)|^[[:space:]]*\.[[:space:]]' <<< "$prompt_code" || true)" "prompt.sh não tem exit, source, . nem eval em código"
assert_eq "" "$(grep -nE 'set -[a-z]*e' <<< "$prompt_code" || true)" "prompt.sh não ativa set -e (é de quem carrega)"
# Controle positivo do filtro de exit/source/eval.
# shellcheck disable=SC2016
# Aspas simples intencionais: é texto de código bash, comparado literalmente.
assert_eq "3" "$(printf '%s\n' '  exit 1' 'source x' '  eval "$y"' 'exit_code=1' | grep -cE '(^|[[:space:];&|(])(exit|source|eval)([[:space:];)]|$)|^[[:space:]]*\.[[:space:]]' || true)" "controle positivo: o filtro acha exit, source e eval, e ignora exit_code="

# Carga limpa: só as globais e as funções esperadas, sem saída (o retrato compgen -v das suítes
# de lib/, com o clean_bash_vars), com lib/config/config.sh carregada antes (CONFIG_*_NAME). Sem
# o NICK_PROMPT_LOGS_DIR no ambiente (NS-75): carregar continua silencioso e sem erro, e só o
# --render (prompt_logs_dir) exige a variável.
prompt_clean_dir="$TEST_TMP/prompt_clean"
mkdir -p "$prompt_clean_dir/tty"
prompt_clean_bash_vars='_|BASH_.*|COLUMNS|LINES|FUNCNAME|LINENO|PIPESTATUS'
prompt_expected_vars="$(printf '%s\n' DESCRIPTION EXCHANGE_DIR JIRA_ID JIRA_LINK NICK_DIR NICK_DOCS_DIR PERMISSION_BLOCK_PO PLAN_PATH PO_TICKET_FORMAT_BLOCK PO_VALIDATION_BLOCK PRODUCTION_BLOCK_PO PROMPT_TEMPLATES_DIR REVIEW_PATH SENTRY_BLOCK_PO SENTRY_BLOCK_TL SENTRY_LINK STACK_BLOCK_DEV STACK_BLOCK_REVIEW STACK_BLOCK_TL TDD_BLOCK_DEV TDD_BLOCK_REVIEW TDD_BLOCK_TL TDD_CRITERIA_BLOCK_TL TECH_LEADER_PLAN_RULES_BLOCK TITLE | LC_ALL=C sort)"
prompt_expected_funcs="$(printf '%s\n' build_permission_blocks build_po_blocks build_production_blocks build_prompt_blocks build_sentry_blocks build_stack_blocks build_tdd_blocks build_tech_leader_blocks exchange_block jira_id_valid prompt_logs_dir render_prompt resume_id_notice warn_legacy_plan | LC_ALL=C sort)"
for prompt_set_e in "" "set -euo pipefail; "; do
  prompt_clean_label="${prompt_set_e:+com set -euo pipefail no chamador, }"
  prompt_clean_rc=0
  timeout 2 env -u NICK_PROMPT_LOGS_DIR bash --norc --noprofile -c "${prompt_set_e}source '$CONFIG_SH'; compgen -v | LC_ALL=C sort > '$prompt_clean_dir/vars_before'; declare -F | sed 's/^declare -f //' | LC_ALL=C sort > '$prompt_clean_dir/funcs_before'; source '$PROMPT_SH' > '$prompt_clean_dir/out' 2>&1; compgen -v | LC_ALL=C sort > '$prompt_clean_dir/vars_after'; declare -F | sed 's/^declare -f //' | LC_ALL=C sort > '$prompt_clean_dir/funcs_after'" < /dev/null || prompt_clean_rc=$?
  assert_eq "0" "$prompt_clean_rc" "${prompt_clean_label}prompt.sh carrega sem erro (com lib/config/config.sh antes e sem o NICK_PROMPT_LOGS_DIR)"
  assert_eq "" "$(cat "$prompt_clean_dir/out" 2> /dev/null || echo 'sem saída gravada')" "${prompt_clean_label}carregar o prompt.sh sem o NICK_PROMPT_LOGS_DIR não imprime nada"
  assert_eq "$prompt_expected_vars" "$(LC_ALL=C comm -13 "$prompt_clean_dir/vars_before" "$prompt_clean_dir/vars_after" 2> /dev/null | grep -vxE "$prompt_clean_bash_vars" || true)" "${prompt_clean_label}carregar o prompt.sh só cria as globais do prompt (respostas, blocos, nomes da árvore e PROMPT_TEMPLATES_DIR)"
  assert_eq "$prompt_expected_funcs" "$(LC_ALL=C comm -13 "$prompt_clean_dir/funcs_before" "$prompt_clean_dir/funcs_after" 2> /dev/null || true)" "${prompt_clean_label}carregar o prompt.sh só define as funções do prompt"
done
if script -qec true /dev/null > /dev/null 2>&1; then
  script -qec "stty cols 80 rows 24; timeout 2 bash --norc --noprofile -c \"source '$CONFIG_SH'; compgen -v | LC_ALL=C sort > '$prompt_clean_dir/tty/vars_before'; source '$PROMPT_SH' > /dev/null 2>&1; compgen -v | LC_ALL=C sort > '$prompt_clean_dir/tty/vars_after'\"" /dev/null < /dev/null > /dev/null 2>&1 || true
  assert_eq "$prompt_expected_vars" "$(LC_ALL=C comm -13 "$prompt_clean_dir/tty/vars_before" "$prompt_clean_dir/tty/vars_after" 2> /dev/null | grep -vxE "$prompt_clean_bash_vars" || true)" "no pseudo-terminal 80x24, carregar o prompt.sh cria as mesmas globais"
else
  echo "  PULADO: script (util-linux) não disponível para o caso no pseudo-terminal"
fi
# Carregado por um caminho relativo, de outro cwd: o caminho dos templates continua absoluto.
prompt_relative="$(realpath --relative-to="$TEST_TMP" "$PROMPT_SH")"
prompt_paths="$(cd "$TEST_TMP" && timeout 2 bash -c "source '$CONFIG_SH'; source '$prompt_relative'; printf '%s' \"\$PROMPT_TEMPLATES_DIR\"" 2> /dev/null || true)"
assert_eq "$TEMPLATES_DIR" "$prompt_paths" "PROMPT_TEMPLATES_DIR é absoluto, ao lado do prompt.sh (pelo BASH_SOURCE)"
# NS-75: o prompt.sh não tem mais um padrão para a pasta dos logs (o auto_scrum/logs/ saiu).
assert_eq "" "$(grep -nE '(^|[^A-Z_])PROMPT_LOGS_DIR|/logs\b' <<< "$prompt_code" || true)" "prompt.sh não tem PROMPT_LOGS_DIR nem pasta de logs padrão em código"
# shellcheck disable=SC2016
# Aspas simples intencionais: são linhas de código bash, comparadas literalmente.
assert_eq "1" "$(printf '%s\n' 'PROMPT_LOGS_DIR="$x/logs"' '  case "${NICK_PROMPT_LOGS_DIR:-}" in' | grep -cE '(^|[^A-Z_])PROMPT_LOGS_DIR|/logs\b' || true)" "controle positivo: o filtro acha PROMPT_LOGS_DIR=.../logs e ignora o NICK_PROMPT_LOGS_DIR"

echo
echo "== prompt.sh: cada função é definida uma vez só =="
for prompt_fn in jira_id_valid warn_legacy_plan build_stack_blocks build_sentry_blocks build_permission_blocks build_production_blocks build_po_blocks build_tdd_blocks build_tech_leader_blocks exchange_block build_prompt_blocks render_prompt resume_id_notice prompt_logs_dir; do
  assert_eq "1" "$(grep -cE "^${prompt_fn}\(\) \{" "$PROMPT_SH" 2> /dev/null || true)" "prompt.sh define $prompt_fn uma vez"
done

echo
echo "== prompt.sh: build_prompt_blocks na ordem de sempre =="
assert_eq "build_stack_blocks;build_sentry_blocks;build_permission_blocks;build_production_blocks;build_po_blocks;build_tdd_blocks;build_tech_leader_blocks" "$(sed -n '/^build_prompt_blocks() {/,/^}/p' "$PROMPT_SH" 2> /dev/null | grep -E '^  build_[a-z_]+_blocks$' | tr -d ' ' | paste -sd ';' -)" "build_prompt_blocks chama os sete build_*_blocks na ordem de antes"

echo
echo "== prompt.sh: render_prompt monta o log =="
render_dir="$TEST_TMP/render_prompt"
mkdir -p "$render_dir"
render_text="$(cd "$render_dir" && timeout 2 bash -c "source '$LOADER_SH'; TITLE='Assunto x'; build_prompt_blocks; render_prompt '$TEMPLATES_DIR' po_discussion '$render_dir/log.md'; cat '$render_dir/log.md'" 2> /dev/null || true)"
assert_contains "$render_text" "Assunto x" "render_prompt expande o TITLE no template"
assert_contains "$render_text" "## Troca de arquivos com o usuário" "render_prompt acrescenta o exchange_block no fim"
# shellcheck disable=SC2016
assert_not_contains "$render_text" '${' "render_prompt não deixa \${...} sem expandir"
# O prompt de toda etapa termina com o bloco da troca, exato, depois de uma linha em branco.
render_tail="$(tail -n "$(($(exchange_expected_block | wc -l) + 1))" "$render_dir/log.md" 2> /dev/null || echo 'sem log')"
assert_eq $'\n'"$(exchange_expected_block)" "$render_tail" "o prompt termina com uma linha em branco e o bloco da troca (.nick/troca/), exato"

echo
echo "== prompt_logs_dir (NS-75): o NICK_PROMPT_LOGS_DIR é obrigatório onde um log é gravado, e só um caminho absoluto vale =="
logs_dir_message="Erro: o NICK_PROMPT_LOGS_DIR, a pasta dos logs do prompt, não foi informado ou não é um caminho absoluto. Quem roda o --render é o nick, que sempre informa essa variável."
logs_dir_case_dir="$TEST_TMP/prompt_logs_dir"
mkdir -p "$logs_dir_case_dir"
# run_logs_dir <case> <setup>: num bash separado, carrega o LOADER_SH (que tira o
# NICK_PROMPT_LOGS_DIR do ambiente), roda <setup> (define a variável, ou não) e chama
# prompt_logs_dir, com stdout e stderr em <case>.out/.err. Imprime o código de saída.
run_logs_dir() {
  local rc=0
  timeout 2 bash -c "source '$LOADER_SH'; $2; prompt_logs_dir" > "$logs_dir_case_dir/$1.out" 2> "$logs_dir_case_dir/$1.err" < /dev/null || rc=$?
  printf '%s' "$rc"
}
for logs_dir_value in /tmp/x "/caminho com espaço/logs" /; do
  logs_dir_case="abs_$(printf '%s' "$logs_dir_value" | md5sum | cut -c1-8)"
  assert_eq "0" "$(run_logs_dir "$logs_dir_case" "export NICK_PROMPT_LOGS_DIR='$logs_dir_value'")" "NICK_PROMPT_LOGS_DIR='$logs_dir_value': prompt_logs_dir retorna 0"
  assert_eq "$logs_dir_value" "$(cat "$logs_dir_case_dir/$logs_dir_case.out" 2> /dev/null || true)" "NICK_PROMPT_LOGS_DIR='$logs_dir_value': imprime o valor no stdout"
  assert_eq "" "$(cat "$logs_dir_case_dir/$logs_dir_case.err" 2> /dev/null || echo 'sem stderr gravado')" "NICK_PROMPT_LOGS_DIR='$logs_dir_value': nada no stderr"
done
for logs_dir_setup in ":" "export NICK_PROMPT_LOGS_DIR=''" "export NICK_PROMPT_LOGS_DIR='relativo'" "export NICK_PROMPT_LOGS_DIR='./logs'" "export NICK_PROMPT_LOGS_DIR='~/logs'" "NICK_PROMPT_LOGS_DIR='/tmp/só-na-shell'"; do
  logs_dir_case="bad_$(printf '%s' "$logs_dir_setup" | md5sum | cut -c1-8)"
  case "$logs_dir_setup" in
    ":") logs_dir_label="sem o NICK_PROMPT_LOGS_DIR" ;;
    *) logs_dir_label="$logs_dir_setup" ;;
  esac
  # A última: uma variável da shell que não foi exportada vale (prompt_logs_dir lê a variável,
  # não o ambiente de um processo filho), então é o controle positivo no mesmo laço.
  if [ "$logs_dir_setup" = "NICK_PROMPT_LOGS_DIR='/tmp/só-na-shell'" ]; then
    assert_eq "0" "$(run_logs_dir "$logs_dir_case" "$logs_dir_setup")" "controle: $logs_dir_label (sem export) também vale: retorna 0"
    continue
  fi
  assert_eq "1" "$(run_logs_dir "$logs_dir_case" "$logs_dir_setup")" "$logs_dir_label: prompt_logs_dir retorna 1"
  assert_eq "" "$(cat "$logs_dir_case_dir/$logs_dir_case.out" 2> /dev/null || echo 'sem stdout gravado')" "$logs_dir_label: nada no stdout"
  assert_eq "$logs_dir_message" "$(cat "$logs_dir_case_dir/$logs_dir_case.err" 2> /dev/null || true)" "$logs_dir_label: a mensagem clara no stderr, exata"
done
# Sem exit (a regra de biblioteca): a falha volta como código, e quem chama continua rodando.
assert_eq "1|continuou" "$(timeout 2 bash -c "source '$LOADER_SH'; prompt_logs_dir 2> /dev/null; printf '%s|continuou' \"\$?\"" 2> /dev/null || true)" "sem o NICK_PROMPT_LOGS_DIR, prompt_logs_dir retorna 1 sem encerrar quem chama"
assert_eq "1|continuou" "$(timeout 2 bash -c "set -euo pipefail; source '$LOADER_SH'; prompt_logs_dir 2> /dev/null || printf '%s|continuou' \"\$?\"" 2> /dev/null || true)" "com set -euo pipefail no chamador, prompt_logs_dir sem a variável só retorna 1"

echo
echo "== shellcheck -x no prompt.sh e nesta suíte =="
if command -v shellcheck > /dev/null 2>&1; then
  for checked in "$PROMPT_SH" "$SCRIPT_DIR/test_prompt.sh"; do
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

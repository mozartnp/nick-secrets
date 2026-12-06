#!/usr/bin/env bash
#
# render_oracle: o oráculo do log do --render (NS-75), único para as duas suítes que o usam
# (bin/tests/test_nick_agent.sh e nick/tests/stages.rs). Até o NS-75 o oráculo era o antigo
# script de linha de comando do auto_scrum, rodado lado a lado; ele saiu do repositório.
#   ORACLE_NICK_BIN=<nick> bash render_oracle.sh <tipo> <saída>
# Com o cwd no projeto alvo, carrega a configuração (lib/config/config.sh, lib/config/keys.sh com
# config_register_nick_keys e o .nick/nick.conf do cwd lido pela ponte, lib/config/bridge.sh, com
# o binário nick de ORACLE_NICK_BIN, obrigatória desde o NS-77; avisos descartados) e o
# auto_scrum/prompt.sh, preenche as respostas com ORACLE_TITLE, ORACLE_DESCRIPTION,
# ORACLE_JIRA_ID, ORACLE_JIRA_LINK, ORACLE_SENTRY_LINK e ORACLE_PLAN_PATH (as ausentes ficam
# vazias; quem chama já as passa como o menu de antes as deixava, aparadas), o plano padrão de
# antes no Desenvolvimento e no Review (.nick/docs/<ID>/plan.md, e o review ao lado) e grava em
# <saída> o prompt de <tipo> pelo build_prompt_blocks e o render_prompt. Nunca o código da casca
# nem o do bin/nick-agent: é isso que as suítes conferem contra ele.
set -euo pipefail

ORACLE_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
# shellcheck source=SCRIPTDIR/../../../lib/config/config.sh
source "$ORACLE_ROOT/lib/config/config.sh"
# shellcheck source=SCRIPTDIR/../../../lib/config/keys.sh
source "$ORACLE_ROOT/lib/config/keys.sh"
# shellcheck source=SCRIPTDIR/../../../lib/config/bridge.sh
source "$ORACLE_ROOT/lib/config/bridge.sh"
config_register_nick_keys
# shellcheck source=SCRIPTDIR/../../../auto_scrum/prompt.sh
source "$ORACLE_ROOT/auto_scrum/prompt.sh"
config_bridge_load "$ORACLE_NICK_BIN" "$(config_cwd_file)" 2> /dev/null
TITLE="${ORACLE_TITLE-}"
DESCRIPTION="${ORACLE_DESCRIPTION-}"
JIRA_ID="${ORACLE_JIRA_ID-}"
JIRA_LINK="${ORACLE_JIRA_LINK-}"
SENTRY_LINK="${ORACLE_SENTRY_LINK-}"
PLAN_PATH="${ORACLE_PLAN_PATH-}"
case "$1" in
  development | review) PLAN_PATH="${PLAN_PATH:-$NICK_DOCS_DIR/$JIRA_ID/plan.md}" ;;
esac
if [ "$1" = "review" ]; then
  REVIEW_PATH="$NICK_DOCS_DIR/$JIRA_ID/review.md"
fi
build_prompt_blocks
render_prompt "$PROMPT_TEMPLATES_DIR" "$1" "$2"

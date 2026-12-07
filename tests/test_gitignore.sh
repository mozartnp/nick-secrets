#!/usr/bin/env bash
#
# test_gitignore: testes em bash puro (sem framework) do .gitignore da raiz deste repositório
# (NS-75, migrados da suíte do antigo script de linha de comando do auto_scrum, removido naquele
# ticket). Até o NS-82 também conferia o .nick/.gitignore que o config_dir_prepare da lib/config/
# criava no projeto alvo (os nomes e o git de verdade); com a lib/config/ fora, isso está em Rust
# (nick/src/docs.rs, módulo config_tests). O git roda sem a configuração global e a de sistema da
# máquina. Nada é escrito no repositório. Achada pelo tests/run_all.sh (make test) sozinha.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

failures=0

# shellcheck source=SCRIPTDIR/../lib/tests/assert.sh
source "$REPO_ROOT/lib/tests/assert.sh"

# git_isolated <args>: git sem a configuração global e a de sistema da máquina (um
# core.excludesFile que ignore .nick/ faria os testes de .gitignore passarem ou falharem à toa).
git_isolated() {
  GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 git "$@"
}

echo "== .gitignore do nick_secrets: .nick/ inteira ignorada, .nick.conf mantido como proteção de legado =="
# Só lê o .gitignore da raiz deste repositório (check-ignore não escreve nada). --no-index:
# confere a regra mesmo pra caminho que não existe ou já é versionado.
for ignored_path in .nick/nick.conf .nick/.gitignore .nick/docs/1/plan.md .nick.conf; do
  assert_eq "ignorado" "$(git_isolated -C "$REPO_ROOT" check-ignore -q --no-index "$ignored_path" 2> /dev/null && echo ignorado || echo 'não ignorado')" "nick_secrets/.gitignore ignora $ignored_path"
  # A regra tem de vir do .gitignore da raiz, e não de .git/info/exclude.
  ignored_source="$(git_isolated -C "$REPO_ROOT" check-ignore -v --no-index "$ignored_path" 2> /dev/null || true)"
  assert_eq ".gitignore:" "${ignored_source%%[0-9]*}" "$ignored_path: a regra vem do .gitignore da raiz"
done
assert_eq "não ignorado" "$(git_isolated -C "$REPO_ROOT" check-ignore -q --no-index auto_scrum/templates/po.md 2> /dev/null && echo ignorado || echo 'não ignorado')" "controle: auto_scrum/templates/po.md não é ignorado"
# auto_scrum/projects/ saiu do repositório (NS-30): nada mais o lê, e o .gitignore não o cita.
assert_eq "" "$(grep -n 'auto_scrum/projects' "$REPO_ROOT/.gitignore" || true)" "o .gitignore da raiz não tem nenhuma linha com auto_scrum/projects"
assert_eq "" "$(git_isolated -C "$REPO_ROOT" ls-files -- auto_scrum/projects 2> /dev/null || echo 'git falhou')" "auto_scrum/projects/ (inclusive o .gitkeep) não é versionado"
# NS-75: o auto_scrum/logs/ e o protótipo do painel saíram, e as linhas deles no .gitignore também.
assert_eq "" "$(grep -nE 'auto_scrum/logs|prototype' "$REPO_ROOT/.gitignore" || true)" "o .gitignore da raiz não tem linha do auto_scrum/logs nem do protótipo (prototype/)"
assert_contains "$(cat "$REPO_ROOT/.gitignore")" "nick/target/" "controle: o .gitignore da raiz foi lido (tem o nick/target/)"

echo
echo "== shellcheck -x nesta suíte =="
if command -v shellcheck > /dev/null 2>&1; then
  sc_rc=0
  sc_out="$(shellcheck -x "$SCRIPT_DIR/test_gitignore.sh" 2>&1)" || sc_rc=$?
  assert_eq "0" "$sc_rc" "shellcheck -x limpo: tests/test_gitignore.sh${sc_out:+ — $sc_out}"
else
  echo "  PULADO: shellcheck não instalado"
fi

echo
if [ "$failures" -gt 0 ]; then
  echo "$failures teste(s) falharam."
  exit 1
fi
echo "Todos os testes passaram."

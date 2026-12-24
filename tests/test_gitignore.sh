#!/usr/bin/env bash
#
# test_gitignore: testes em bash puro (sem framework) do .gitignore da raiz deste repositório
# (NS-75, migrados da suíte do antigo script de linha de comando do auto_scrum, removido naquele
# ticket). Até o NS-82 também conferia o .nick/.gitignore que o config_dir_prepare da lib/config/
# criava no projeto alvo (os nomes e o git de verdade); com a lib/config/ fora, isso está em Rust
# (nick/src/docs.rs, módulo config_tests). Desde o NS-92 a raiz ignora o conteúdo de .nick/
# (.nick/*), e não a pasta, para que o .nick/.gitignore que o nick grava valha e o .nick/HISTORY.md
# seja versionado. O git roda sem a configuração global e a de sistema da máquina, num repositório
# de mktemp -d com uma cópia do .gitignore da raiz. Nada é escrito no repositório. Achada pelo
# tests/run_all.sh (make test) sozinha.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

failures=0

# shellcheck source=SCRIPTDIR/assert.sh
source "$REPO_ROOT/tests/assert.sh"

# git_isolated <args>: git sem a configuração global e a de sistema da máquina (um
# core.excludesFile que ignore .nick/ faria os testes de .gitignore passarem ou falharem à toa).
git_isolated() {
  GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 git "$@"
}

TEST_TMP="$(mktemp -d)"
trap 'rm -rf "$TEST_TMP"' EXIT

# gitignore_repo <dir> <linha 1>: repositório git em <dir> com o .gitignore da raiz, com a 1ª linha
# trocada por <linha 1> quando ela é dada (controle positivo).
gitignore_repo() {
  mkdir -p "$1"
  git_isolated init -q "$1"
  if [ -n "${2:-}" ]; then
    { printf '%s\n' "$2"; tail -n +2 "$REPO_ROOT/.gitignore"; } > "$1/.gitignore"
  else
    cp "$REPO_ROOT/.gitignore" "$1/.gitignore"
  fi
}

# ignore_state <repo> <caminho>: "ignorado" ou "não ignorado". --no-index: confere a regra mesmo
# pra caminho que não existe ou já é versionado.
ignore_state() {
  git_isolated -C "$1" check-ignore -q --no-index "$2" 2> /dev/null && echo ignorado || echo 'não ignorado'
}

# ignore_source <repo> <caminho>: o arquivo da regra que decide (ex: ".gitignore:" ou ".nick/.gitignore:").
ignore_source() {
  local source
  source="$(git_isolated -C "$1" check-ignore -v --no-index "$2" 2> /dev/null || true)"
  echo "${source%%[0-9]*}"
}

# O .nick/.gitignore que o nick grava no projeto (a constante GITIGNORE de nick/src/docs.rs, com a linha
# do histórico).
NICK_GITIGNORE='*
!.gitignore
!nick.conf
!HISTORY.md'

echo "== .gitignore do nick_secrets: a raiz ignora o conteúdo de .nick/ (.nick/*), não a pasta =="
assert_eq "1" "$(grep -cx '\.nick/\*' "$REPO_ROOT/.gitignore" || true)" "o .gitignore da raiz tem a linha .nick/*"
assert_eq "0" "$(grep -cx '/\{0,1\}\.nick/\{0,1\}' "$REPO_ROOT/.gitignore" || true)" "o .gitignore da raiz não ignora a pasta .nick/ inteira (isso anularia o .nick/.gitignore)"

echo
echo "== sem .nick/.gitignore (clone antes do nick criá-lo): tudo em .nick/ ignorado pela raiz, .nick.conf como proteção de legado =="
bare="$TEST_TMP/sem_nick_gitignore"
gitignore_repo "$bare"
for ignored_path in .nick/nick.conf .nick/.gitignore .nick/HISTORY.md .nick/docs/1/plan.md .nick.conf; do
  assert_eq "ignorado" "$(ignore_state "$bare" "$ignored_path")" "nick_secrets/.gitignore ignora $ignored_path"
  # A regra tem de vir do .gitignore da raiz, e não de .git/info/exclude.
  assert_eq ".gitignore:" "$(ignore_source "$bare" "$ignored_path")" "$ignored_path: a regra vem do .gitignore da raiz"
done
assert_eq "não ignorado" "$(ignore_state "$bare" auto_scrum/templates/po.md)" "controle: auto_scrum/templates/po.md não é ignorado"

echo
echo "== com o .nick/.gitignore do nick: ele decide o que de .nick/ é versionado =="
nicked="$TEST_TMP/com_nick_gitignore"
gitignore_repo "$nicked"
mkdir -p "$nicked/.nick"
printf '%s\n' "$NICK_GITIGNORE" > "$nicked/.nick/.gitignore"
for kept_path in .nick/HISTORY.md .nick/nick.conf .nick/.gitignore; do
  assert_eq "não ignorado" "$(ignore_state "$nicked" "$kept_path")" "com o .nick/.gitignore do nick, $kept_path não é ignorado"
  assert_eq ".nick/.gitignore:" "$(ignore_source "$nicked" "$kept_path")" "$kept_path: quem decide é o .nick/.gitignore"
done
assert_eq "ignorado" "$(ignore_state "$nicked" .nick/docs/1/plan.md)" "com o .nick/.gitignore do nick, .nick/docs/1/plan.md continua ignorado"
assert_eq "ignorado" "$(ignore_state "$nicked" .nick.conf)" "com o .nick/.gitignore do nick, .nick.conf continua ignorado"

# Controle positivo: com a pasta inteira ignorada (.nick/, a linha de antes do NS-92), o git nem
# lê o .nick/.gitignore, e o histórico fica fora do git.
control="$TEST_TMP/controle_pasta_ignorada"
gitignore_repo "$control" ".nick/"
mkdir -p "$control/.nick"
printf '%s\n' "$NICK_GITIGNORE" > "$control/.nick/.gitignore"
assert_eq "ignorado" "$(ignore_state "$control" .nick/HISTORY.md)" "controle positivo: com .nick/ na raiz, o .nick/HISTORY.md fica ignorado mesmo com o .nick/.gitignore do nick"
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

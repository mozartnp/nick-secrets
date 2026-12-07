#!/usr/bin/env bash
#
# test_gitignore: testes em bash puro (sem framework) dos .gitignore do nick (NS-75, migrados da
# suíte do antigo script de linha de comando do auto_scrum, removido neste ticket): o
# .nick/.gitignore que o config_dir_prepare cria no projeto alvo (consistente com os nomes da
# biblioteca e conferido com o git de verdade) e o .gitignore da raiz deste repositório. O git roda
# sem a configuração global e a de sistema da máquina. Nada é escrito no repositório. Achada pelo
# tests/run_all.sh (make test) sozinha.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
CONFIG_SH="$REPO_ROOT/lib/config/config.sh"

failures=0

# Diretório-base temporário único da suíte: cada caso usa um subdiretório dele, e nada é
# escrito dentro do repositório.
TEST_TMP="$(mktemp -d)"
trap 'rm -rf "$TEST_TMP"' EXIT

# shellcheck source=SCRIPTDIR/../lib/tests/assert.sh
source "$REPO_ROOT/lib/tests/assert.sh"

# git_isolated <args>: git sem a configuração global e a de sistema da máquina (um
# core.excludesFile que ignore .nick/ faria os testes de .gitignore passarem ou falharem à toa).
git_isolated() {
  GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 git "$@"
}

# O NICK_DIR vem do CONFIG_NICK_DIR_NAME do config.sh (até o NS-78, do NICK_DIR do
# auto_scrum/prompt.sh, que saiu; o lado Rust, docs::NICK_DIR_NAME, é conferido contra ele em
# nick/tests/config_registry.rs).
echo "== consistência: CONFIG_NICK_DIR_NAME, CONFIG_CWD_FILE_NAME e a exceção !nick.conf do .nick/.gitignore =="
nick_consistency="$(timeout 2 bash -c "source '$CONFIG_SH'; printf '%s|%s|%s' \"\$CONFIG_NICK_DIR_NAME/nick.conf\" \"\$CONFIG_CWD_FILE_NAME\" \"\$(basename \"\$CONFIG_CWD_FILE_NAME\")\"" 2> /dev/null || true)"
assert_eq "$(cut -d'|' -f2 <<< "$nick_consistency")" "$(cut -d'|' -f1 <<< "$nick_consistency")" "\$CONFIG_NICK_DIR_NAME/nick.conf = CONFIG_CWD_FILE_NAME"
nick_consistency_dir="$TEST_TMP/nick_consistency"
mkdir -p "$nick_consistency_dir"
(cd "$nick_consistency_dir" && timeout 2 bash -c "source '$CONFIG_SH'; config_dir_prepare" > /dev/null 2>&1 || true)
assert_eq "!$(cut -d'|' -f3 <<< "$nick_consistency")" "$(sed -n 3p "$nick_consistency_dir/.nick/.gitignore" 2> /dev/null || true)" "a linha !nick.conf do .gitignore = basename de CONFIG_CWD_FILE_NAME"
assert_eq "true" "$([ -n "$(cut -d'|' -f3 <<< "$nick_consistency")" ] && echo true || echo false)" "consistência: os valores foram lidos (amostra não vazia)"

echo
echo "== git real: o .nick/.gitignore padrão deixa só .gitignore e nick.conf versionáveis; !docs/ e !docs/** abrem os docs =="
git_dir="$TEST_TMP/git_proof"
mkdir -p "$git_dir/cwd/.nick"
git_isolated -C "$git_dir/cwd" init -q 2> /dev/null || true
# A árvore de um projeto com o agente aberto: o nick.conf (o bin/nick-init grava) e o resto
# pelo config_dir_prepare (que o nick, em Rust, repete antes de lançar: NS-81).
printf '%s\n' 'JAIL_ENABLED="false"' > "$git_dir/cwd/.nick/nick.conf"
prepare_rc=0
(cd "$git_dir/cwd" && timeout 2 bash -c "source '$CONFIG_SH'; config_dir_prepare" > /dev/null 2>&1) || prepare_rc=$?
assert_eq "0" "$prepare_rc" "git real: config_dir_prepare termina com código 0"
mkdir -p "$git_dir/cwd/.nick/docs/SC-1"
printf 'png' > "$git_dir/cwd/.nick/troca/prova.png"
printf 'plano' > "$git_dir/cwd/.nick/docs/SC-1/plan.md"
assert_eq "$(printf '%s\n' '?? .nick/.gitignore' '?? .nick/nick.conf')" "$(git_isolated -C "$git_dir/cwd" status --porcelain --untracked-files=all 2> /dev/null || echo 'sem git')" "git real: com o .gitignore padrão, só .nick/.gitignore e .nick/nick.conf aparecem (nada de troca/ nem docs/)"
printf '%s\n' '!docs/' '!docs/**' >> "$git_dir/cwd/.nick/.gitignore"
git_status="$(git_isolated -C "$git_dir/cwd" status --porcelain --untracked-files=all 2> /dev/null || echo 'sem git')"
assert_contains "$git_status" "?? .nick/docs/SC-1/plan.md" "git real: com !docs/ e !docs/**, .nick/docs/SC-1/plan.md passa a aparecer"
assert_not_contains "$git_status" "troca" "git real: com !docs/ e !docs/**, troca/ continua ignorada"

echo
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

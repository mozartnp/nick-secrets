#!/usr/bin/env bash
#
# test_legacy_refs: guarda de referências mortas (NS-75). O auto_scrum.sh e o modo
# --requisitos-jail dele saíram do repositório; nenhum documento ou código que continua valendo
# pode citá-los. A varredura cobre README.md, FAQ.md, docs/ai-jail.md, docs/motores.md, docs/repeticao.md
# (NS-105), docs/instrucoes.md (NS-92), Makefile, bin/, install/ e nick/src/,
# com as subpastas de teste (bin/tests/, install/tests/; até o NS-83 também a lib/). Ficam de fora o
# arquivo de apresentação da raiz (histórico), a .nick/ (configuração e docs dos tickets) e o nick/target/ (build). Esta
# suíte mora em tests/ da raiz, a única pasta de suíte fora da varredura, então pode citar as
# strings proibidas sem acusar a si mesma. A varredura recebe a raiz por parâmetro
# (legacy_refs_scan), e o controle positivo a roda contra uma cópia montada num mktemp -d, com
# arquivos plantados. Achada pelo tests/run_all.sh (make test) sozinha.
# NS-78: o auto_scrum/prompt.sh e o envsubst também saíram, mas só são proibidos nos documentos e
# no Makefile (o que o usuário lê e roda): no código e nos testes, os dois nomes aparecem como
# histórico ("no lugar do antigo prompt.sh"), na doc técnica da substituição (nick/src/prompt.rs
# repete o envsubst) e em testes que precisam do nome (a reinstalação por cima de uma instalação
# antiga, as guardas estruturais), e o código já é guardado pelas guardas estruturais (decisão do
# analista, .nick/HISTORY.md, NS-83).
# NS-79: a lib/claude/ (claude.sh e permissions.json) saiu, com o mesmo critério do NS-78: as regras
# moram em nick/src/claude/, e os documentos e o Makefile não podem mais citar a lib/claude nem o
# claude.sh. No código e nos testes o nome aparece como histórico e nas guardas.
# NS-80: a lib/jail/ (jail.sh e allow_hosts.txt) saiu, com o mesmo critério: a jail mora em
# nick/src/jail/, e os documentos e o Makefile não podem mais citar a lib/jail nem o jail.sh.
# NS-83 (decisão A3 do analista): fim do bash em execução. Os nomes das peças removidas
# (CODE_REFS) são recusados nos documentos e no Makefile e também no código de produção: em
# nick/src/, o texto fora dos módulos de teste (#[cfg(test)] seguido de `mod ... {`), sem as
# linhas de comentário (//); no install/install.sh, sem as linhas de comentário (#). Em nick/src/ também o
# Command::new("bash"). Comentários de histórico e testes que precisam do nome continuam podendo
# citá-los. A regra é simples, em bash, de propósito: a guarda precisa, em Rust, fica no
# nick/tests/agent.rs (o teste estrutural do comando de um agente), e as duas se completam. A
# pasta lib/ saiu do repositório (o tests/assert.sh morava em lib/tests/), então saiu do escopo.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

failures=0

# Diretório-base temporário único da suíte: nada é escrito dentro do repositório.
TEST_TMP="$(mktemp -d)"
trap 'rm -rf "$TEST_TMP"' EXIT

# shellcheck source=SCRIPTDIR/assert.sh
source "$ROOT_DIR/tests/assert.sh"

# As strings proibidas.
LEGACY_REFS=(auto_scrum.sh --requisitos-jail INSTALL.md)
# O escopo, relativo à raiz: arquivos e pastas (as pastas com tudo o que há dentro).
DOC_SCOPE=(README.md FAQ.md docs/ai-jail.md docs/motores.md docs/repeticao.md docs/instrucoes.md Makefile)
LEGACY_SCOPE=("${DOC_SCOPE[@]}" bin install nick/src)

# As strings proibidas só nos documentos (NS-78, NS-79 com a lib/claude, NS-80 com a lib/jail,
# NS-81 com o bin/nick-agent e a ponte, NS-82 com o bin/nick-init e NS-83 com a lib/config) e o
# escopo delas. O nick-agent e o nick-init já cobrem o bin/nick-agent e o bin/nick-init.
DOC_REFS=(prompt.sh envsubst lib/claude claude.sh lib/jail jail.sh nick-agent __bridge nick-init lib/config)

# As strings proibidas no código de produção (NS-83, decisão A3): em nick/src/ (fora dos módulos
# #[cfg(test)], fora de comentários) e no install/install.sh (fora de comentários). Só em nick/src/
# também o BASH_RUN (também com o caminho completo, std::process::Command::new("bash"), que contém
# a mesma string).
CODE_REFS=(bin/nick-agent bin/nick-init lib/config lib/jail lib/claude prompt.sh)
BASH_RUN='Command::new("bash")'

# production_refs <root> <rel> <comment> <cut> <refs...>: imprime, uma por linha (<rel>:<linha>:
# <texto>), cada linha de código de produção de <root>/<rel> que contém (texto fixo) uma das
# <refs>. Linhas cujo primeiro caractere não branco começa <comment> (// ou #) são comentário e
# ficam de fora. Com <cut> 1, ficam de fora os módulos de teste: uma linha que começa com
# #[cfg(test)], seguida (depois de outros atributos #[...]) de um `mod <nome> {` no começo da
# linha, abre um módulo cujo corpo é pulado até o `}` no começo de uma linha (o rustfmt fecha
# assim um módulo de topo); a varredura continua depois dele. Um #[cfg(test)] sobre outro item (um
# impl ou um `mod x;` só de teste) não pula nada: o item é lido como produção (review do NS-83; até
# lá a varredura parava no primeiro #[cfg(test)] e não lia o resto do launcher).
production_refs() {
  local root="$1" rel="$2" comment="$3" cut="$4" refs
  shift 4
  refs="$(printf '%s\n' "$@")"
  # A lista vai pelo ambiente (ENVIRON), e não por -v, que interpretaria as barras invertidas.
  REFS="$refs" awk -v rel="$rel" -v comment="$comment" -v cut="$cut" '
    BEGIN { n = split(ENVIRON["REFS"], refs, "\n") }
    cut == 1 && in_test { if (index($0, "}") == 1) in_test = 0; next }
    cut == 1 && index($0, "#[cfg(test)]") == 1 { pending = 1; next }
    cut == 1 && pending && index($0, "#[") == 1 { next }
    cut == 1 && pending {
      pending = 0
      if ($0 ~ /^(pub(\(crate\))? )?mod [A-Za-z_][A-Za-z0-9_]* \{/) { in_test = 1; next }
    }
    {
      text = $0
      sub(/^[ \t]+/, "", text)
      if (index(text, comment) == 1) next
      for (i = 1; i <= n; i++) {
        if (refs[i] != "" && index($0, refs[i]) > 0) {
          print rel ":" FNR ":" $0
          next
        }
      }
    }' "$root/$rel"
}

# code_refs_scan <root>: as CODE_REFS (e o BASH_RUN, só em nick/src/) no código de produção de
# <root> (NS-83). Sem nenhuma, não imprime nada. O que não existe em <root> é pulado (a cópia do
# controle positivo não tem tudo).
code_refs_scan() {
  local root="$1" file
  if [ -d "$root/nick/src" ]; then
    while IFS= read -r -d '' file; do
      production_refs "$root" "${file#"$root"/}" "//" 1 "${CODE_REFS[@]}" "$BASH_RUN"
    done < <(find "$root/nick/src" -type f -name '*.rs' -print0 | LC_ALL=C sort -z)
  fi
  if [ -f "$root/install/install.sh" ]; then
    production_refs "$root" install/install.sh "#" 0 "${CODE_REFS[@]}"
  fi
}

# refs_scan <root> <refs...> -- <scope...>: imprime, uma por linha (<caminho relativo>:<linha>:
# <texto>), cada citação de uma das <refs> em <scope> de <root>. Sem nenhuma, não imprime nada. Um
# item do escopo que não existe em <root> é pulado (a cópia do controle positivo não tem todos).
refs_scan() {
  local root="$1" item args=()
  shift
  while [ "$1" != "--" ]; do
    args+=(-e "$1")
    shift
  done
  shift
  for item in "$@"; do
    [ -e "$root/$item" ] || continue
    (cd "$root" && grep -rnHIF "${args[@]}" -- "$item") || true
  done
}

# legacy_refs_scan <root>: refs_scan das LEGACY_REFS no LEGACY_SCOPE.
legacy_refs_scan() {
  refs_scan "$1" "${LEGACY_REFS[@]}" -- "${LEGACY_SCOPE[@]}"
}

# doc_refs_scan <root>: refs_scan das DOC_REFS no DOC_SCOPE (NS-78).
doc_refs_scan() {
  refs_scan "$1" "${DOC_REFS[@]}" -- "${DOC_SCOPE[@]}"
}

install_doc_present() {
  if [ -e "$1/INSTALL.md" ] || [ -L "$1/INSTALL.md" ]; then
    printf '%s\n' INSTALL.md
  fi
}

echo "== referências mortas: ${LEGACY_REFS[*]} =="
assert_eq "" "$(install_doc_present "$ROOT_DIR")" "INSTALL.md foi removido"
for scope_item in "${LEGACY_SCOPE[@]}"; do
  assert_exists "$ROOT_DIR/$scope_item" "guarda: $scope_item existe (a varredura não pula nada do repositório)"
done
assert_eq "" "$(legacy_refs_scan "$ROOT_DIR")" "nenhuma citação de ${LEGACY_REFS[*]} em ${LEGACY_SCOPE[*]}"

echo
echo "== controle positivo: uma cópia com arquivos plantados faz a guarda acusar =="
copy="$TEST_TMP/copy"
mkdir -p "$copy/lib/config" "$copy/bin/tests" "$copy/install/tests" "$copy/nick/src" \
  "$copy/nick/target" "$copy/.nick/docs" "$copy/tests" "$copy/docs"
for file in "${DOC_SCOPE[@]}" bin/tests/test_x.sh install/tests/test_y.sh nick/src/a.rs; do
  : > "$copy/$file"
done
assert_eq "" "$(legacy_refs_scan "$copy")" "controle: a cópia sem nada plantado está limpa"
assert_eq "" "$(install_doc_present "$copy")" "controle: a cópia começa sem INSTALL.md"
: > "$copy/INSTALL.md"
assert_eq "INSTALL.md" "$(install_doc_present "$copy")" "controle: o INSTALL.md plantado é detectado"
printf '%s\n' 'x' 'veja auto_scrum.sh --requisitos-jail' > "$copy/bin/tests/test_x.sh"
printf '%s\n' '// o auto_scrum.sh fazia isso' > "$copy/nick/src/a.rs"
printf '%s\n' 'Rode --requisitos-jail.' > "$copy/docs/ai-jail.md"
printf '%s\n' 'auto_scrum.sh' > "$copy/install/tests/test_y.sh"
printf '%s\n' 'test: auto_scrum.sh' > "$copy/Makefile"
printf '%s\n' 'auto_scrum.sh' > "$copy/README.md"
printf '%s\n' 'Veja INSTALL.md.' > "$copy/FAQ.md"
printf '%s\n' 'Veja INSTALL.md.' > "$copy/docs/motores.md"
printf '%s\n' 'Rode o auto_scrum.sh.' > "$copy/docs/repeticao.md"
# Fora do escopo: nenhum destes pode aparecer (a lib/ saiu do escopo no NS-83, com a pasta).
printf '%s\n' '# rode o auto_scrum.sh' > "$copy/lib/config/keys.sh"
printf '%s\n' 'auto_scrum.sh --requisitos-jail' 'Historicamente: INSTALL.md.' > "$copy/ABOUT.md"
assert_contains "$(refs_scan "$copy" INSTALL.md -- ABOUT.md)" \
  'ABOUT.md:2:Historicamente: INSTALL.md.' "controle: a referência histórica foi plantada no ABOUT.md"
printf '%s\n' 'auto_scrum.sh' > "$copy/.nick/docs/plan.md"
printf '%s\n' 'auto_scrum.sh' > "$copy/nick/target/build.rs"
printf '%s\n' 'auto_scrum.sh' > "$copy/tests/test_legacy_refs.sh"
planted="$(legacy_refs_scan "$copy")"
for planted_line in "bin/tests/test_x.sh:2:veja auto_scrum.sh --requisitos-jail" \
  "nick/src/a.rs:1:// o auto_scrum.sh fazia isso" "docs/ai-jail.md:1:Rode --requisitos-jail." "install/tests/test_y.sh:1:auto_scrum.sh" \
  "FAQ.md:1:Veja INSTALL.md." "docs/motores.md:1:Veja INSTALL.md." "docs/repeticao.md:1:Rode o auto_scrum.sh." \
  "Makefile:1:test: auto_scrum.sh" "README.md:1:auto_scrum.sh"; do
  assert_contains "$planted" "$planted_line" "controle: a guarda acusa $planted_line"
done
assert_eq "9" "$(grep -c . <<< "$planted" || true)" "controle: nove citações, uma por arquivo plantado no escopo"
for outside in ABOUT.md .nick/ nick/target/ tests/ lib/; do
  assert_eq "" "$(grep -F -- "$outside" <<< "$planted" | grep -vE '^(bin|install)/tests/' || true)" "controle: $outside fica fora da varredura"
done

echo
echo "== NS-78 a NS-83: os documentos e o Makefile não citam o prompt.sh, o envsubst, a lib/claude, o claude.sh, a lib/jail, o jail.sh, o nick-agent, a ponte, o nick-init nem a lib/config =="
for scope_item in "${DOC_SCOPE[@]}"; do
  assert_exists "$ROOT_DIR/$scope_item" "guarda: $scope_item existe"
done
assert_eq "" "$(doc_refs_scan "$ROOT_DIR")" "nenhuma citação de ${DOC_REFS[*]} em ${DOC_SCOPE[*]}"
# Controle positivo: numa cópia, os documentos plantados são acusados, e o código e os testes não.
doc_copy="$TEST_TMP/doc_copy"
mkdir -p "$doc_copy/nick/src" "$doc_copy/bin/tests" "$doc_copy/docs"
: > "$doc_copy/Makefile"
printf '%s\n' 'Requer o envsubst.' 'o nick chama o nick __bridge' > "$doc_copy/FAQ.md"
printf '%s\n' 'envsubst' > "$doc_copy/docs/ai-jail.md"
printf '%s\n' '__bridge' > "$doc_copy/docs/motores.md"
printf '%s\n' 'crie com o bin/nick-init' > "$doc_copy/docs/repeticao.md"
printf '%s\n' 'x' 'monta pelo auto_scrum/prompt.sh' 'as regras ficam em lib/claude/permissions.json' 'a lista padrão fica em lib/jail/allow_hosts.txt' 'o launcher é o bin/nick-agent' 'crie a configuração com o bin/nick-init' 'o registro fica na lib/config' > "$doc_copy/README.md"
printf '%s\n' 'test: bash auto_scrum/prompt.sh' > "$doc_copy/Makefile"
printf '%s\n' '// repete o envsubst' > "$doc_copy/nick/src/prompt.rs"
printf '%s\n' 'echo auto_scrum/prompt.sh' 'source lib/claude/claude.sh' 'source lib/jail/jail.sh' 'bin/nick-agent __bridge' 'bin/nick-init' > "$doc_copy/bin/tests/test_x.sh"
doc_planted="$(doc_refs_scan "$doc_copy")"
for planted_line in "docs/ai-jail.md:1:envsubst" "docs/motores.md:1:__bridge" "docs/repeticao.md:1:crie com o bin/nick-init" "FAQ.md:1:Requer o envsubst." "README.md:2:monta pelo auto_scrum/prompt.sh" "README.md:3:as regras ficam em lib/claude/permissions.json" "README.md:4:a lista padrão fica em lib/jail/allow_hosts.txt" "README.md:5:o launcher é o bin/nick-agent" "README.md:6:crie a configuração com o bin/nick-init" "README.md:7:o registro fica na lib/config" "FAQ.md:2:o nick chama o nick __bridge" "Makefile:1:test: bash auto_scrum/prompt.sh"; do
  assert_contains "$doc_planted" "$planted_line" "controle: a guarda dos documentos acusa $planted_line"
done
assert_eq "12" "$(grep -c . <<< "$doc_planted" || true)" "controle: doze citações; o nick/src/ e o bin/tests/ ficam fora desta guarda"

echo
echo "== NS-83: o código de produção não cita as peças removidas nem roda bash =="
# Controle positivo numa cópia: as linhas de produção plantadas são acusadas, e o comentário e o
# trecho de teste (depois do #[cfg(test)]) não.
code_copy="$TEST_TMP/code_copy"
mkdir -p "$code_copy/nick/src" "$code_copy/install"
printf '%s\n' 'let p = "lib/config/keys.sh";' 'let c = Command::new("bash");' '    // até o NS-81 o bin/nick-agent rodava isso' \
  '#[cfg(test)]' 'mod tests { fn t() { Command::new("bash"); } }' > "$code_copy/nick/src/a.rs"
printf '%s\n' '# o antigo lib/jail/jail.sh' 'source bin/nick-init' > "$code_copy/install/install.sh"
code_planted="$(code_refs_scan "$code_copy")"
for planted_line in 'nick/src/a.rs:1:let p = "lib/config/keys.sh";' 'nick/src/a.rs:2:let c = Command::new("bash");' \
  'install/install.sh:2:source bin/nick-init'; do
  assert_contains "$code_planted" "$planted_line" "controle: a guarda do código acusa $planted_line"
done
assert_eq "3" "$(grep -c . <<< "$code_planted" || true)" "controle: exatamente as três linhas de produção; o comentário e o trecho de teste ficam de fora"
# Review do NS-83: o #[cfg(test)] que não abre um módulo com corpo (o impl Host só de teste do
# launcher, o mod snapshot; do projects.rs) não encerra a varredura, e depois de um módulo de teste
# no meio do arquivo a produção volta a ser lida. Só o corpo do módulo de teste fica de fora.
printf '%s\n' '#[cfg(test)]' 'impl Host {' '    fn fake() -> Host { Host::new("bin/nick-agent") }' '}' \
  '#[cfg(test)]' '#[path = "x.rs"]' 'pub(crate) mod snapshot;' \
  'fn load() { let p = "lib/config/keys.sh"; }' \
  '#[cfg(test)]' 'mod helpers {' '    fn h() { Command::new("bash"); }' '}' \
  'fn after() { let c = Command::new("bash"); }' \
  '#[cfg(test)]' 'pub(crate) mod tests {' '    fn t() { let p = "prompt.sh"; }' '}' > "$code_copy/nick/src/a.rs"
: > "$code_copy/install/install.sh"
code_planted="$(code_refs_scan "$code_copy")"
for planted_line in 'nick/src/a.rs:3:    fn fake() -> Host { Host::new("bin/nick-agent") }' \
  'nick/src/a.rs:8:fn load() { let p = "lib/config/keys.sh"; }' \
  'nick/src/a.rs:13:fn after() { let c = Command::new("bash"); }'; do
  assert_contains "$code_planted" "$planted_line" "controle: depois de um #[cfg(test)] que não é módulo, ou de um módulo de teste no meio, a guarda acusa $planted_line"
done
assert_eq "3" "$(grep -c . <<< "$code_planted" || true)" "controle: o corpo dos módulos de teste (o do meio e o do fim) fica de fora"
# O bash com o caminho completo também é acusado, e só em nick/src (não no install.sh, que é bash).
printf '%s\n' 'let o = std::process::Command::new("bash").output();' > "$code_copy/nick/src/b.rs"
printf '%s\n' 'Command::new("bash")' > "$code_copy/install/install.sh"
code_planted="$(code_refs_scan "$code_copy")"
assert_contains "$code_planted" 'nick/src/b.rs:1:let o = std::process::Command::new("bash").output();' "controle: a guarda do código acusa o std::process::Command::new(\"bash\")"
assert_not_contains "$code_planted" "install/install.sh" "controle: o Command::new(\"bash\") só é recusado em nick/src"
# Cada string recusada, numa linha de produção.
for ref in "${CODE_REFS[@]}"; do
  printf '%s\n' "x = \"$ref\"" > "$code_copy/nick/src/a.rs"
  printf '%s\n' "x=\"$ref\"" > "$code_copy/install/install.sh"
  rm -f "$code_copy/nick/src/b.rs"
  code_planted="$(code_refs_scan "$code_copy")"
  assert_eq "2" "$(grep -c . <<< "$code_planted" || true)" "controle: $ref é acusada em nick/src e no install.sh"
done
# No repositório real.
for scope_item in nick/src install/install.sh; do
  assert_exists "$ROOT_DIR/$scope_item" "guarda: $scope_item existe"
done
assert_eq "" "$(code_refs_scan "$ROOT_DIR")" "nenhuma citação de ${CODE_REFS[*]} (nem de Command::new(\"bash\") em nick/src) no código de produção"

echo
echo "== shellcheck -x nesta suíte =="
if command -v shellcheck > /dev/null 2>&1; then
  sc_rc=0
  sc_out="$(shellcheck -x "$SCRIPT_DIR/test_legacy_refs.sh" 2>&1)" || sc_rc=$?
  assert_eq "0" "$sc_rc" "shellcheck -x limpo: test_legacy_refs.sh${sc_out:+ — $sc_out}"
else
  echo "  PULADO: shellcheck não instalado"
fi

echo
if [ "$failures" -gt 0 ]; then
  echo "$failures teste(s) falharam."
  exit 1
fi
echo "Todos os testes passaram."

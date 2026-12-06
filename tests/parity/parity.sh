# shellcheck shell=bash
#
# parity.sh: the parity tool of the migration to Rust (NS-76, created in the NS-77, kept for the
# slices R2 to R4). It runs the bash version and the Rust version of a piece of the nick on the
# same case and compares their stdout, stderr and exit code byte by byte (cmp). A test library,
# loaded with source by a script of cases (tests/parity/<piece>_cases.sh): no shebang, no
# executable bit, no set of its own, no exit, source nor eval, every function parity_ and every
# global PARITY_. Its name doesn't start with test_, so tests/run_all.sh never runs it alone; its
# guard suite is tests/test_parity_tool.sh (see ABOUT.md, "Migração para Rust: leitura do
# nick.conf, ponte e paridade (NS-77)").
#
#   parity_init <work_dir>
#       resets the counters and keeps every output under <work_dir> (created). The settings
#       below go back to their defaults; set them after it.
#   parity_case <name> <case_dir> <cmd_bash> <cmd_rust>
#       runs each command string with bash -c, in a process of its own, with a clean and
#       explicit environment (env -i with PATH, the HOME of the case and LC_ALL, nothing else:
#       an inherited variable named like a key, STACK_DESCRIPTION=... in the shell of whoever
#       runs it, would change the bash side), the cwd at <case_dir> (by cd inside the bash, so
#       $PWD is the logical path, symbolic links included), the stdin at /dev/null and a time
#       limit. Prints "  OK: <name>" or "  DIFERENÇA: <name> (<what differed>)" followed by both
#       sides in a visible form (cat -A: \r, NUL and invalid bytes don't hide), and returns 0 or
#       1. A side that runs out of time is always a difference, even when both do.
#   parity_report <file>
#       writes the summary (cases, equal, different, the date, the commit of git rev-parse HEAD,
#       whether the tree had uncommitted changes, each case and the differences) in Markdown.
#
# Settings (globals, read by parity_case):
#   PARITY_LC_ALL   the locale of the cases (default C.UTF-8);
#   PARITY_PATH     the PATH of the cases (default /usr/local/bin:/usr/bin:/bin);
#   PARITY_TIMEOUT  the time limit of each side, in seconds (default 10).

PARITY_WORK_DIR=""
PARITY_LC_ALL="C.UTF-8"
PARITY_PATH="/usr/local/bin:/usr/bin:/bin"
PARITY_TIMEOUT=10
PARITY_CASES=0
PARITY_EQUAL=0
PARITY_DIFFERENT=0
PARITY_NAMES=()
PARITY_RESULTS=()

# parity_init <work_dir>: see the header.
parity_init() {
  PARITY_WORK_DIR="$1"
  PARITY_LC_ALL="C.UTF-8"
  PARITY_PATH="/usr/local/bin:/usr/bin:/bin"
  PARITY_TIMEOUT=10
  PARITY_CASES=0
  PARITY_EQUAL=0
  PARITY_DIFFERENT=0
  PARITY_NAMES=()
  PARITY_RESULTS=()
  mkdir -p "$PARITY_WORK_DIR"
  : > "$PARITY_WORK_DIR/differences.md"
}

# parity_run <side_prefix> <home> <case_dir> <cmd>: runs <cmd> for one side (see parity_case),
# with its stdout, stderr and code in <side_prefix>.out/.err/.rc.
parity_run() {
  local prefix="$1" home="$2" dir="$3" cmd="$4" rc=0
  timeout "$PARITY_TIMEOUT" env -i PATH="$PARITY_PATH" HOME="$home" LC_ALL="$PARITY_LC_ALL" \
    bash -c "cd -- $(printf '%q' "$dir") && {
$cmd
}" < /dev/null > "$prefix.out" 2> "$prefix.err" || rc=$?
  printf '%s\n' "$rc" > "$prefix.rc"
}

# parity_show <label> <file>: prints <label> and <file> in the visible form (cat -A), indented.
parity_show() {
  printf '    %s:\n' "$1"
  if [ -s "$2" ]; then
    cat -A -- "$2" | sed 's/^/      /'
  else
    printf '      (vazio)\n'
  fi
}

# parity_case <name> <case_dir> <cmd_bash> <cmd_rust>: see the header.
parity_case() {
  local name="$1" dir="$2" cmd_bash="$3" cmd_rust="$4" case_work home diffs=() stream label
  PARITY_CASES=$((PARITY_CASES + 1))
  case_work="$PARITY_WORK_DIR/$PARITY_CASES"
  home="$case_work/home"
  mkdir -p "$home"
  parity_run "$case_work/bash" "$home" "$dir" "$cmd_bash"
  parity_run "$case_work/rust" "$home" "$dir" "$cmd_rust"
  if [ "$(cat "$case_work/bash.rc")" = "124" ] || [ "$(cat "$case_work/rust.rc")" = "124" ]; then
    diffs+=("tempo esgotado")
  else
    cmp -s "$case_work/bash.out" "$case_work/rust.out" || diffs+=("stdout")
    cmp -s "$case_work/bash.err" "$case_work/rust.err" || diffs+=("stderr")
    cmp -s "$case_work/bash.rc" "$case_work/rust.rc" || diffs+=("código")
  fi
  PARITY_NAMES+=("$name")
  if [ "${#diffs[@]}" -eq 0 ]; then
    PARITY_EQUAL=$((PARITY_EQUAL + 1))
    PARITY_RESULTS+=("igual")
    printf '  OK: %s\n' "$name"
    return 0
  fi
  label="$(printf '%s, ' "${diffs[@]}")"
  label="${label%, }"
  PARITY_DIFFERENT=$((PARITY_DIFFERENT + 1))
  PARITY_RESULTS+=("diferente ($label)")
  {
    printf '  DIFERENÇA: %s (%s)\n' "$name" "$label"
    for stream in out err; do
      parity_show "bash ($stream)" "$case_work/bash.$stream"
      parity_show "rust ($stream)" "$case_work/rust.$stream"
    done
    printf '    código: bash: %s, rust: %s\n' "$(cat "$case_work/bash.rc")" "$(cat "$case_work/rust.rc")"
  } | tee -a "$PARITY_WORK_DIR/differences.md"
  return 1
}

# parity_report <file>: see the header.
parity_report() {
  local file="$1" index commit dirty=""
  commit="$(git rev-parse HEAD 2> /dev/null || echo 'desconhecido')"
  if [ -n "$(git status --porcelain 2> /dev/null || true)" ]; then
    dirty=" (com mudanças ainda não commitadas na árvore)"
  fi
  {
    printf '# Relatório de paridade\n\n'
    printf -- '- Data: %s\n' "$(date '+%Y-%m-%d %H:%M:%S %z')"
    printf -- '- Commit: %s%s\n' "$commit" "$dirty"
    printf -- '- Casos: %s\n' "$PARITY_CASES"
    printf -- '- Iguais: %s\n' "$PARITY_EQUAL"
    printf -- '- Diferentes: %s\n\n' "$PARITY_DIFFERENT"
    printf '## Casos\n\n| Caso | Resultado |\n|---|---|\n'
    for index in "${!PARITY_NAMES[@]}"; do
      printf '| %s | %s |\n' "${PARITY_NAMES[$index]}" "${PARITY_RESULTS[$index]}"
    done
    if [ "$PARITY_DIFFERENT" -gt 0 ]; then
      printf '\n## Diferenças (os dois lados com cat -A)\n\n```\n'
      cat "$PARITY_WORK_DIR/differences.md"
      printf '```\n'
    fi
  } > "$file"
}

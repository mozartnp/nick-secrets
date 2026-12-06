# shellcheck shell=bash
#
# bridge.sh: the bash side of the bridge of the config (NS-77, decision D1 of the epic NS-76).
# The reader of the project config is in Rust (nick/src/config.rs), and bin/nick-agent, still in
# bash until the R5, reaches it through the binary: `nick __bridge config load <file>` and
# `nick __bridge config legacy-check <dir>` (nick/src/bridge.rs). Temporary: it goes away in the
# R5, with the launcher. Part of the config library (lib/config/), so it follows its rules: loading
# it only defines functions (prints nothing, creates no variable), no shebang, no executable bit,
# no set of its own (it works with or without set -e in the caller), no exit, source nor eval,
# every function config_bridge_, and nothing read from a global of the caller but the registry
# (CONFIG_KEYS, read through config_key_index of lib/config/config.sh, loaded and registered
# before).
#
# The binary comes as a parameter (bin/nick-agent gets it from the nick, NICK_BIN): never looked
# up in the PATH. The protocol is strict, by lines (ABOUT.md, "Migração para Rust: leitura do
# nick.conf, ponte e paridade (NS-77)"): anything out of it is an error, never presumed.

# config_bridge_legacy_check <nick_bin> <dir>: the check of the old .nick.conf in <dir> (the $PWD
# of the caller, the logical path the message shows), by the binary. Its stderr goes straight to
# the caller's; returns its code (0, or 1 when only the old file exists).
config_bridge_legacy_check() {
  local nick_bin="$1" dir="$2" rc=0
  "$nick_bin" __bridge config legacy-check "$dir" || rc=$?
  return "$rc"
}

# config_bridge_load <nick_bin> <file>: reads the config <file> by the binary and assigns, with
# printf -v, the global of each key it gives (the documented exception of the library: it writes
# the globals of the registered keys, and nothing else). The warnings of the binary go straight to
# the caller's stderr. Each line of its stdout must be KEY=value with KEY in CONFIG_KEYS (exact
# match) and given only once; the value is the rest of the line, literally (split at the first =).
# Everything is checked before anything is assigned: any line out of that, or the binary exiting
# with a code other than 0, assigns nothing and returns 1, with a message on stderr. The code 1 is
# the failure of the protocol, which the binary already explains on stderr (a file it can't read),
# so it gets no second message. A key the file doesn't give keeps its value (the caller starts
# them empty).
config_bridge_load() {
  local nick_bin="$1" file="$2" rc=0 line key known seen=" " index
  local lines=() keys=() values=()
  # Not $(...): the process substitution keeps the trailing bytes of the last value, and wait
  # gives the code of the binary (set -e can't see a failure inside it).
  mapfile -t lines < <("$nick_bin" __bridge config load "$file")
  wait "$!" || rc=$?
  if [ "$rc" -ne 0 ]; then
    if [ "$rc" -ne 1 ]; then
      echo "Erro: o binário nick falhou na leitura da configuração $file (código $rc)." >&2
    fi
    return 1
  fi
  for line in "${lines[@]}"; do
    key="${line%%=*}"
    known="yes"
    config_key_index "$key" > /dev/null || known=""
    case "$line" in
      *=*) ;;
      *) known="" ;;
    esac
    case "$seen" in
      *" $key "*) known="" ;;
    esac
    if [ -z "$known" ]; then
      echo "Erro: o binário nick respondeu algo inesperado na leitura da configuração $file." >&2
      return 1
    fi
    seen+="$key "
    keys+=("$key")
    values+=("${line#*=}")
  done
  for index in "${!keys[@]}"; do
    printf -v "${keys[$index]}" '%s' "${values[$index]}"
  done
  return 0
}

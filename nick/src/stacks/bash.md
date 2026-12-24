## Bash

Vale para: <pastas ou extensões do projeto>

- Comece com `#!/usr/bin/env bash` e `set -euo pipefail`.
- Aspas em toda expansão (`"$var"`, `"$@"`); nunca interprete a saída de `ls`.
- `$(...)` em vez de crases; `local` nas variáveis de função.
- Funções pequenas e uma `main` no fim.
- Arquivo temporário com `mktemp`, limpo por `trap`.
- Erro vai para o stderr, com código de saída diferente de zero.
- `shellcheck` sem avisos.

Fonte: Google Shell Style Guide (google.github.io/styleguide/shellguide.html); ShellCheck wiki
(shellcheck.net); manual do Bash, "The Set Builtin"
(www.gnu.org/software/bash/manual).

# Instruções do projeto

Este arquivo é lido em toda sessão, pelo Claude e pelo Codex. Ele guarda só as regras que
valem em toda tarefa e o índice das regras por assunto.

## Regras que valem sempre

- Antes de escrever, mudar ou revisar código, leia o `QUALITY.md`: as regras de código do
  projeto ficam lá.

<!-- Idioma, commit, permissões e testes: uma regra por item, no imperativo. -->

## Como mudar estas instruções

- Regra que vale em toda tarefa, ou cuja violação causa um dano que um revert não desfaz, fica
  neste arquivo; regra de código fica no `QUALITY.md`; regra de um assunto fica em
  `docs/regras/<assunto>.md` (no máximo 8 KiB), com uma linha no índice abaixo. Cada regra
  mora num lugar só: ao mover uma, apague a origem.
- Uma regra do projeto vai para estas instruções, nunca só para a memória do agente: o outro
  motor não a vê.
- Uma regra que mudou é substituída no lugar. A decisão antiga, ou a regra que deixou de
  valer, vira um registro em `.nick/HISTORY.md`, no formato do cabeçalho dele; registre só o
  que explica uma regra de hoje ou evita repetir um erro.
- Este arquivo e o `CLAUDE.md` (só a linha `@AGENTS.md`) somam no máximo 16 KiB.

## Índice de regras por assunto

Leia o arquivo do assunto só quando a tarefa tocar nele.

<!-- Uma linha por arquivo, pelos caminhos: "Ao mexer em `caminho/`, leia `docs/regras/x.md`."
Só o assunto quando não há caminho: "Ao escrever um teste, leia `docs/regras/testes.md`." -->

## Histórico

Consulte `.nick/HISTORY.md` só em caso de dúvida sobre o motivo de uma regra ou decisão
antiga; busque pelo ID do ticket ou pelo assunto (ex: `grep -n -A5 'NS-41' .nick/HISTORY.md`)
e leia só o trecho. Nunca carregue o arquivo inteiro.

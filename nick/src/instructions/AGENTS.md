# Instruções do projeto

Este arquivo é lido em toda sessão, pelo Claude e pelo Codex. Ele guarda só as regras que
valem em toda tarefa e o índice das regras por assunto. O padrão destes arquivos está em
`docs/regras/instrucoes.md`: siga-o ao mudar qualquer regra.

## Regras que valem sempre

<!-- Idioma, commit, permissões, qualidade e testes: uma regra por item, no imperativo. -->

## Índice de regras por assunto

Leia o arquivo do assunto só quando a tarefa tocar nele.

- Ao mexer nas instruções do projeto (este arquivo, `docs/regras/` ou o histórico), leia
  `docs/regras/instrucoes.md`.

## Histórico

Consulte `.nick/HISTORY.md` só em caso de dúvida sobre o motivo de uma regra ou decisão
antiga; busque pelo ID do ticket ou pelo assunto (ex: `grep -n -A5 'NS-41' .nick/HISTORY.md`)
e leia só o trecho. Nunca carregue o arquivo inteiro.

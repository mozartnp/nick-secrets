## Regras de permissão dos agentes

Vale para: <pastas ou extensões do projeto>

- Menor privilégio: libere só o que a tarefa precisa; o resto pede confirmação ou é negado.
- Negue o que nunca deve acontecer (ler segredos como `.env` e `~/.ssh`, `rm -rf`, `sudo`,
  `git push --force`) e peça confirmação para o que sai do projeto ou não se desfaz (commit,
  push, publicar).
- No Claude Code, `deny` vence `ask`, que vence `allow`: uma liberação ampla não abre exceção a
  uma negação.
- Regra por prefixo de comando não segura sozinha o que é crítico: o mesmo efeito sai por
  outro caminho (`sh -c`, outro interpretador, um script); junte com sandbox ou jail.
- No Codex, cada `prefix_rule` traz a justificativa e exemplos que devem casar (`match`) e que
  não devem (`not_match`), conferidos ao carregar as regras.
- As regras do projeto ficam versionadas (`.claude/settings.json`); o `settings.local.json` é
  pessoal e fica fora do git.
- Mudança nas permissões é mudança de segurança: passa pelo review.

Fonte: Claude Code docs, "Settings" e "Identity and Access Management" (code.claude.com);
Codex docs, "Rules" (developers.openai.com).

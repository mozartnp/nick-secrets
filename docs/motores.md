# Motores de agentes

## Claude

1. Instale o [Claude Code](https://claude.ai/code) e confira se `claude --version` funciona
   no seu terminal.
2. Execute `claude` fora do Nick e da jail e siga as instruções de login. Com a jail ativa,
   o Nick monta o estado do Claude para que o agente use essa mesma sessão de login.
3. No Nick, escolha **Claude** no passo do motor ao abrir o agente.

### Permissões

O Nick aplica suas [regras de permissão](../nick/src/claude/permissions.json) em todas as
sessões Claude que abre, dentro e fora da jail. As regras incluem ações bloqueadas e ações
que exigem confirmação. A etapa de Desenvolvimento usa o modo `auto` do Claude Code.

### MCPs do Jira e do Sentry

Configure os servidores que seu projeto usa no `.mcp.json` e habilite a opção correspondente
no Nick, `JIRA_ENABLED` ou `SENTRY_ENABLED`. Para autenticar um servidor com OAuth, abra
`claude` na raiz do projeto, fora da jail, e use `/mcp`. Assim, o Claude pode abrir o
navegador para concluir o login.

## Codex

Para abrir uma sessão com o Codex, escolha **Codex** no passo do motor. A TUI avisa
se o executável estiver fora do `PATH` ao escolher esse motor.

1. Instale o Codex CLI pelo guia oficial: <https://developers.openai.com/codex>.
2. Faça o login uma vez, fora do nick e da jail, com `codex login`. Com a jail ligada, o agente usa esse mesmo
   login (a pasta `~/.codex` é montada na jail).
3. Confira a versão: `codex --version`. O nick exige a **0.174.0 ou mais nova** e recusa abrir o
   agente com uma versão menor ou que ele não consiga ler.

### Permissões

O nick grava as próprias regras de permissão (deny e ask) em `~/.codex/rules/nick.rules` (ou em
`$CODEX_HOME/rules/nick.rules`; o `CODEX_HOME`, se usado, tem de ser um caminho absoluto) a cada abertura sem
a jail. Com a jail, elas ficam somente leitura dentro
dela. Os outros arquivos de `~/.codex/rules/` não são tocados.

### MCPs do Jira e do Sentry

Num projeto com `JIRA_ENABLED="true"` ou `SENTRY_ENABLED="true"`, o
agente Codex recebe o MCP correspondente. O login de cada MCP é feito uma vez, fora do nick e fora da
jail, e vale também dentro dela:

```bash
codex mcp login jira -c mcp_servers.jira.url="https://mcp.atlassian.com/v2/mcp" -c mcp_oauth_credentials_store="file"
codex mcp login sentry -c mcp_servers.sentry.url="https://mcp.sentry.dev/mcp" -c mcp_oauth_credentials_store="file"
```

O login fica em `~/.codex/.credentials.json`, e o Codex renova o token sozinho quando ele vence.

### Confiança no projeto

Se o projeto tiver uma pasta `.codex/`, o Codex pergunta se você confia nela. Ao confiar, a
configuração e os hooks dela passam a valer. O nick não responde por você.

Veja também o [guia do sandbox](ai-jail.md) e o [README](../README.md).

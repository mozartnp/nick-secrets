# Claude Code: regras de permissão e sessão

Vale para `nick/src/claude/` (`permissions.json`, `mod.rs`) e para o argv do `claude` que o nick
monta. As regras gerais de arquivo de permissão estão no `QUALITY.md` (seção "Regras de
permissão dos agentes").

## Regras de deny/ask

- Toda sessão do `claude` aberta pelo nick, em todas as etapas, com ou sem jail, recebe as
  regras de `nick/src/claude/permissions.json`, inline, com `--settings "<conteúdo>"`, sempre
  primeiro, antes do `--permission-mode`. Com a jail: `ai-jail <opções> -- claude --settings ...`.
- O `permissions.json` é `{"permissions": {"deny": [...], "ask": [...]}}`, sem `allow`,
  `defaultMode` nem outra chave, além de `"disableAgentView": true` (desliga o segundo plano do
  `claude`). Ele vai embutido no binário (`include_str!`): ausente ou vazio quebra a compilação,
  e mudar uma regra exige recompilar (`make install`).
- O formato e as regras obrigatórias são conferidos em `nick/tests/claude.rs` com o
  `serde_json`, só em `[dev-dependencies]`. Nenhuma regra (`Bash(`/`Read(`) fora do
  `permissions.json`: nem no código de produção de `nick/src`, nem nos templates.
- O nick não cria nem altera `.claude/settings*.json` do projeto alvo nem
  `~/.claude/settings.json` (teste com cwd e `HOME` temporários). As regras de `--settings` se
  somam às do usuário e do projeto, e deny/ask vencem allow.
- Sempre ativo, sem flag e sem fallback: nenhuma chave de configuração liga ou desliga as regras,
  e não há pergunta "seguir sem as regras?". Um projeto que precise de uma ação bloqueada roda o
  agente fora do nick.
- deny = irreversível ou fora do projeto: privilégio (`sudo`, `su`, `doas`), destruição em
  massa (`rm -rf` e variantes de ordem e de opção longa), reescrita do remote
  (`git push --force`/`-f`; `--force*` cobre `--force-with-lease`) e segredos fora do projeto
  (`~/.ssh`, `~/.aws`, `~/.gnupg`). ask = versionamento e perda de trabalho local:
  `git add`/`commit`/`push`, `git reset --hard`, `git clean`, `git checkout --`, `git restore`,
  `git branch -D` e a leitura de `.env`/`.env.*` do projeto. Nenhuma regra está nas duas listas
  (teste).
- Sintaxe: `Bash(<padrão>)` com `*` como curinga em qualquer posição e `Read(<glob>)` com `~/`
  para o home e `**` recursivo. Uma regra com sintaxe inválida pode ser ignorada sem aviso: a
  cada atualização do Claude Code, reconfira a sintaxe.
- O casamento é pelo texto do comando: as regras são uma grade contra erro do agente, não um
  isolamento (`bash -c "sudo ..."`, `git -C . push -f`, `cat .env` e `git push origin +main`
  passam). O isolamento é a jail.
- Um agente Codex recebe as mesmas regras traduzidas em `nick/src/codex/nick.rules`: mudar uma
  regra aqui exige mudar a tradução (`docs/regras/codex.md`).

## Instrução de não contornar uma recusa

- Toda sessão aberta pelo nick recebe uma instrução fixa de sistema (`claude::permission_notice`,
  a fonte única): uma recusa por regra de permissão, ou um pedido de confirmação negado pelo
  usuário, é decisão do usuário; o agente não obtém o mesmo efeito por outro meio (script,
  `bash -c`, `sh -c`, `python -c`, outro interpretador, outra ferramenta ou outra forma de
  escrever o comando), para, diz qual comando foi recusado e por qual regra, e pergunta como
  seguir. Vale só para o que uma regra recusou: comandos permitidos continuam liberados.
- Entrega: um único `--append-system-prompt`, sempre, em todas as etapas, com e sem jail, no
  lançamento e na retomada. Ordem, com uma linha em branco entre os avisos: instrução → aviso da
  jail (só com a jail ligada) → aviso do ID (só na retomada com o ID mudado).
- Uma retomada com o resultado da suíte (`suite.md`) leva a mensagem como último argumento,
  depois do `--name`; sem mensagem, o argv da retomada não muda.
- O texto foi capturado em `bin/tests/fixtures/argv/aviso_permissao.txt`, o gabarito dos
  diferenciais de argv: mudar o texto de propósito exige mudar o fixture junto. A frase não é
  copiada nos templates nem no `prompt.rs`.
- Não use hooks `PreToolUse` para isso: também só veem o texto do comando e exigiriam gravar no
  `.claude/settings*.json` do projeto alvo.

## Argv e sessão

- Só o `nick/src/claude/` tem o que é do `claude` (guarda em `nick/tests/agent.rs`, com
  controle positivo): `claude::args` monta todo o argv, inclusive a sessão, o `--name` e o
  prompt. No código de produção dos outros arquivos de `src/` não entram a frase da instrução,
  `continued-in`, `continuedInSessionId`, `"cwd":"` nem `permissions.json`.
- Modo auto só na etapa de Desenvolvimento: o agente de tipo `development` sobe com
  `--permission-mode auto`, os outros no modo padrão; na retomada, quem decide é a etapa.
  deny/ask valem em qualquer modo.
- O arquivo da conversa é `<config_dir>/projects/<pasta>/<sessão>.jsonl`, com a pasta igual ao
  `dir` com cada caractere fora de `[A-Za-z0-9-]` trocado por `-` (`claude::conversation_file`).
  A cadeia `continued-in` é seguida com no máximo 50 saltos, sem ciclo, o próximo sendo um UUID
  minúsculo com arquivo e dono da sessão atual; o id de sessão é checado só por
  `launch::is_session_id`, a regra única do crate.
- `claude::conversation_cwd` lê o `cwd` da primeira linha com `"cwd":"`, sem decodificar JSON:
  linha com dois `"cwd":"`, valor com `\` ou vazio dão "desconhecido". Um NUL no arquivo faz a
  cadeia parar e o `cwd` não ser lido; uma linha com UTF-8 inválido é pulada. A leitura é em
  streaming.

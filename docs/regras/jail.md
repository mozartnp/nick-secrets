# Jail (ai-jail): verificação e opções

Vale para `nick/src/jail/` e para quem mexe no lançamento de um agente com
`JAIL_ENABLED="true"`. Rede e portas: `docs/regras/jail-rede.md`. Home, clipboard, aviso ao
agente e leitura de outro projeto: `docs/regras/jail-ambiente.md`.

## Princípios

- O nick integra o ai-jail, não reimplementa isolamento. Ele não instala, não baixa nem embute o
  binário: `ai-jail` é o nome no `PATH`, sem caminho absoluto.
- A jail é do nick inteiro: só `"true"` exato em `JAIL_ENABLED` liga, para todo agente e toda
  etapa. É opt-in (padrão `"false"`); valor inválido desliga com o aviso de valor.
- Quem pede jail nunca roda sem: não existe pergunta "seguir sem jail?" nem variável de ambiente
  que pule a verificação. Uma jail quebrada falha também ao liberar a jail de um agente.
- Os comandos da suíte antes do Review (`launcher::prepare_check`) passam pela mesma verificação e
  pelas mesmas opções de um agente, mais o `PATH` e o `VIRTUAL_ENV` da venv do projeto por `--env`
  (`suite-agente.md`).
- Mudanças nas chaves da jail do `.nick/nick.conf` (`JAIL_ENABLED`, `JAIL_ALLOW_HOSTS`,
  `JAIL_FORWARD_PORTS`) passam pelo review de PR: desligar a flag tira a jail do time inteiro, e
  cada host ou porta amplia o acesso do agente.

## Verificação (`jail::check`)

- Desligada, não faz nada (nem procura o binário, nem `--version`). Ligada: valida os valores
  (clipboard, hosts, portas), procura o binário, confere a versão e roda `ai-jail <opções> --
  true`, com as mesmas opções do lançamento, com o cwd num diretório temporário (a verificação
  nunca grava nada no projeto alvo e não toca no estado do agente).
- Versão suportada: `>= 3.2.0` e `< 4.0.0`, numa constante só (`jail::VERSION_MIN`), de onde saem
  a checagem, as mensagens ("3.2.0 ou mais nova da série 3.x") e o teste README × código. O
  formato aceito do `ai-jail --version` (só o stdout) é exatamente `ai-jail X.Y.Z`, partes
  numéricas sem zero à esquerda e com até 9 dígitos, sem sufixo; a comparação é numérica. Fora
  da faixa ou ilegível, para com a versão encontrada, a suportada e "atualize o ai-jail".
- Quando sair o 4.x, um ticket confere o comportamento e sobe o teto. A cada atualização do
  ai-jail, reconfira com `--dry-run` o texto do aviso ao agente e as strings de
  `jail::landlock_state`.
- Se a verificação falhar, a mensagem traz o caminho da configuração, a saída do ai-jail
  (controles trocados por `?`), as saídas (corrigir o problema acima ou `JAIL_ENABLED="false"`),
  o aviso de arquivo compartilhado e a lista de `jail::requirements`; nenhum agente abre.
- `jail::requirements` é a fonte única de "o que instalar e como" (mensagem de erro e barra do
  nick): detecta a plataforma (`uname -s` e `ID`/`ID_LIKE` do `/etc/os-release`, lido linha a
  linha), mostra `[ok]`/`[falta]`/`[atualizar]` e o comando de cada item. Só mostra os comandos,
  nunca os roda.
- Cada comando de `jail::INSTALL_COMMANDS` aparece literal no README; os níveis do
  `JAIL_CLIPBOARD`, as opções de `jail::options` e a versão de `VERSION_MIN` também (testes).

## Opções (`jail::options`)

- `jail::options` é a fonte única das opções, todas na linha de comando, para nenhuma depender
  da configuração do ai-jail de cada pessoa. Base, sempre: `--no-save-config --no-status-bar
  --clean --agent-state --toolchains --no-github --no-ssh --no-aws --no-kube --no-gcloud
  --no-docker-config --no-docker --no-inherit-env`; depois as do nível de `JAIL_CLIPBOARD`, um
  `--map` por toolchain, o `--map` e o `--env` dos navegadores do Playwright, um `--allow-host`
  por host e um `--forward-port` por porta.
- `--no-save-config`: sem ele, o ai-jail grava no projeto um `.ai-jail` com o argv inteiro (o
  prompt, com conteúdo de tickets e erros), que pode ir para o git. `--no-status-bar`: a barra
  do ai-jail briga com a interface do agente. Os dois vão também na verificação, para um
  ai-jail que não os aceite falhar ali.
- `--clean` ignora o perfil do projeto salvo pela tela de onboarding do ai-jail 3.x; o nick não
  lê, não apaga nem altera esse perfil. Os `--no-*` são explícitos porque a configuração global
  do ai-jail continua valendo com `--clean` (um `github = true` global abriria o token).
- `--` antes do comando (`ai-jail <opções> -- <agente> ...`), e o comando é o agente, a primeira
  palavra depois do `--` (o ai-jail a usa para achar o estado dele).
- Com a jail ligada, uma lista de opções vazia ou que não começa por `--no-save-config` nunca
  lança o `ai-jail`: o nick sai com erro e não abre o agente (sem isso, o ai-jail abriria só com
  a configuração global, talvez com o token do GitHub).
- Só o `nick/src/jail/` monta opção do `ai-jail` (guarda em `nick/tests/agent.rs`, com controle
  positivo): fora dele o código de produção não tem `--no-save-config`, `--allow-host`,
  `--forward-port`, `--no-inherit-env`, `--map`, `--terminal-passthrough` nem o
  `allow_hosts.txt`. Dentro dele, cada opção de base aparece uma vez, `--allow-host` e
  `--forward-port` uma vez, `--map` quatro vezes (toolchains, Playwright, regras do Codex e
  projetos ligados) e `--env` uma (`env_option`,
  usada pelo Playwright e pela venv da suíte).
- Opções proibidas em todo o `nick/src`: `--bootstrap` (sobrescreveria o
  `~/.claude/settings.json`), `--init` (grava configuração), `--rw-map`, `--overlay-map`,
  `--network`, `--no-private-home`, `--exec`, `--github`, `--ssh`, `--aws`, `--kube`,
  `--gcloud`, `--docker-config`, `--docker`, `--inherit-env`, `--no-agent-state` e
  `--no-network`. A busca é por opção inteira (o `--github` não casa com o `--no-github`).
- O nick não grava `.ai-jail`, e o `nick/src/jail/` não muda de grupo de processo. O nick não
  lê, gera, valida nem apaga o `.ai-jail`, o perfil do projeto nem a configuração global do
  ai-jail; personalização (ex: `ro_maps`, `mask`) é só pela configuração global de cada pessoa.

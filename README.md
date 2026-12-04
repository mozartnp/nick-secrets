# nick_secrets

Ferramentas pessoais de automação do dia a dia.

## O programa `nick`

`nick` é a casca das ferramentas: uma TUI (como o `htop`) com uma árvore à esquerda, como o
explorador do VS Code (módulo > projeto > ticket > agente), e à direita o painel do que está
selecionado. Por enquanto o único módulo é o auto_scrum, e a TUI cadastra projetos e mantém a
lista de tickets de cada um. O resto do fluxo continua no
`auto_scrum.sh` (abaixo).

Para instalar, rode na raiz do repositório (sem `sudo`):

```bash
make install
```

O passo a passo, com os requisitos, o `PATH`, a atualização e a desinstalação (`make uninstall`),
está no [INSTALL.md](INSTALL.md). Depois, é só rodar `nick` em qualquer terminal. O diretório de
onde ele é aberto não muda nada. As teclas de cada item da árvore aparecem no rodapé da TUI.

- **Projetos:** são cadastrados na TUI, informando o caminho da pasta. Todo projeto cadastrado
  precisa ter `.nick/nick.conf`. Quando a pasta não tem o arquivo, a TUI oferece criá-lo pelo
  botão "Criar configuração", que roda o `bin/nick-init` na pasta do projeto. Também dá para rodar
  o `bin/nick-init` à mão antes de cadastrar. Remover um projeto só tira o cadastro do nick: nenhum
  arquivo do projeto é apagado, mas os tickets dele saem do banco junto.
- **Tickets:** abrem a partir de um projeto disponível (com a pasta e o `.nick/nick.conf` no
  lugar). Cada ticket tem um título, o ID do Jira e a etapa atual (PO, Tech Leader, Dev, Review
  ou Concluído), que só o operador muda, com o histórico das mudanças. Sem o ID, o nick gera um
  ID provisório, que pode ser trocado depois. Um ticket pode ser ocultado, sem sair do banco, e
  restaurado depois. O painel de cada ticket mostra a etapa, o histórico e se o plano e o review
  existem em `.nick/docs/<ID>/`; os agentes do ticket ficam abaixo dele na árvore. Os tickets ficam só no banco do nick:
  a única ação que mexe no projeto é a troca do ID, que renomeia a pasta `.nick/docs/<ID>/`
  (sem nunca sobrescrever outra).
- **Agentes:** a partir de um ticket, a TUI oferece os mesmos tipos de conversa do menu do
  `auto_scrum`, faz as mesmas perguntas (a descrição longa abre no seu `$EDITOR`, ou no `nano`),
  monta o mesmo prompt do script, mostra o prompt final e pede a confirmação antes de abrir. O
  `claude` abre num terminal embutido, ao lado da lista, na pasta do projeto e com a configuração
  dele: o agente roda na jail ou fora dela conforme o `JAIL_ENABLED` do `.nick/nick.conf` do
  projeto, e fora dela a TUI avisa no topo do terminal. Vários agentes, de tickets e projetos
  diferentes, ficam abertos ao mesmo tempo, e o filtro "agentes ativos" da árvore mostra todos.
- **Atalho entre a lista e o terminal:** `Ctrl+\` por padrão. Para trocar, abra
  "Configurações" no módulo, na árvore. O terminal integrado do VS Code fica com o `Ctrl+\` (é
  atalho dele, "dividir editor"). Para usar o nick ali, troque o atalho nas Configurações ou
  acrescente uma vez ao `keybindings.json` do usuário (`Ctrl+Shift+P` → "Preferences: Open
  Keyboard Shortcuts (JSON)"; no Linux, fica em `~/.config/Code/User/keybindings.json`), dentro
  da lista `[...]`:

  ```json
  {
    "key": "ctrl+\\",
    "command": "workbench.action.terminal.sendSequence",
    "args": { "text": "\u001c" },
    "when": "terminalFocus"
  }
  ```
- **Banco:** o cadastro fica num SQLite em `$XDG_STATE_HOME/nick/nick.db`, ou em
  `~/.local/state/nick/nick.db` quando `XDG_STATE_HOME` não está definida.
- **Logs dos prompts:** os prompts que o nick monta ficam em
  `$XDG_STATE_HOME/nick/logs/<projeto>-<id>/` (ou `~/.local/state/nick/logs/...`), uma pasta por
  projeto. O `auto_scrum.sh` continua gravando os dele em `auto_scrum/logs/`.
- **Instalação e repositório:** o `nick` instalado pelo `make install` leva junto os arquivos de
  que precisa e não depende mais da pasta do repositório (pode movê-la ou apagá-la; para
  atualizar ou desinstalar, um clone novo serve, veja o [INSTALL.md](INSTALL.md)). Rodado de
  dentro do repositório (`cargo run`), ele usa os arquivos do próprio repositório.

## Módulos

### auto_scrum

Script bash que automatiza a abertura de conversas no Claude Code para as 4 etapas de
um fluxo de trabalho: **PO** (avaliar/criar ticket), **Tech Leader** (criar plano),
**Desenvolvimento** e **Review**. Em vez de copiar/colar manualmente um prompt de
template e preencher os dados na mão toda vez, o script pergunta os dados daquela
etapa, monta o prompt final e já abre o `claude` com ele.

#### Requisitos

- [`claude`](https://claude.ai/code) no PATH.
- `envsubst` (pacote `gettext` — geralmente já vem instalado; em Arch: `sudo pacman -S gettext`).
- Um editor de texto no `$EDITOR` (fallback: `nano`).
- Opcional, só para rodar o agente dentro do sandbox (`JAIL_ENABLED="true"`): ai-jail e, no
  Linux, bubblewrap — veja a seção [Sandbox (ai-jail)](#sandbox-ai-jail).

#### Uso

```bash
./auto_scrum/auto_scrum.sh [--requisitos-jail]
```

Rode da raiz do projeto alvo (o diretório atual é o projeto).

1. Configuração do projeto (stack e flags): vem do `.nick/nick.conf` do diretório atual (o
   script mostra de onde carregou); sem ele o script para, dizendo como criá-lo. Veja "Stack
   por projeto" abaixo.
2. Escolha o tipo de conversa no menu (PO, Tech Leader, Desenvolvimento ou Review).
3. Responda o roteiro de perguntas daquela etapa. Campos de descrição longa abrem
   `$EDITOR` num arquivo temporário (salve e feche para continuar) — colar texto grande
   direto no terminal buga a exibição, por isso a descrição sempre passa pelo editor.
4. O prompt final é mostrado na tela e salvo em `auto_scrum/logs/<tipo>_<timestamp>.md`,
   seguido de uma linha que diz se a jail está ativa ou desligada.
5. Confirme (`s`/`N`) para abrir o `claude` com esse prompt em uma sessão nova, ou
   cancele — o prompt gerado continua salvo no log.

Toda sessão do `claude` aberta pelo nick recebe um conjunto fixo de regras de permissão
(ações bloqueadas e ações que pedem confirmação), sempre ativas, com ou sem jail. Elas ficam
em `lib/claude/permissions.json`; sem esse arquivo, o script para antes de abrir o `claude`.
Um projeto que precise de uma ação bloqueada roda o `claude` fora do nick. Toda sessão também
recebe a instrução de não contornar uma recusa dessas regras por outro caminho: o agente para e
pergunta.

O `auto_scrum` lê `JAIL_ENABLED` da configuração do projeto: com `"true"`, o `claude` de
todas as etapas roda dentro do sandbox ai-jail, e o script para logo depois de carregar a
configuração (antes de qualquer pergunta) se a jail não funcionar nesta máquina. Veja a
seção [Sandbox (ai-jail)](#sandbox-ai-jail).

O menu termina com a opção **Sair (q)**: o número dela, ou `q`/`Q`, encerra o script sem
fazer nada — nenhum log gravado, nada criado no projeto e o `claude` não é aberto.

Cada etapa roda de forma independente (normalmente em terminais separados); não há
encadeamento automático entre elas — por exemplo, depois do Review, quem decide se volta
para o Desenvolvimento é o humano, lendo o resultado.

`auto_scrum/logs/*.md` é gitignorado (é um registro de trabalho pessoal, não artefato
do projeto). Os templates ficam em `auto_scrum/templates/` e podem ser editados
livremente sem tocar no script.

#### Stack por projeto

Os prompts e o menu usam a configuração do projeto: a stack técnica (ex: "Django, DRF,
PostgreSQL" ou "Rust, Actix") e flags opt-in que ligam ou desligam partes dos prompts e do
menu. Essa configuração fica num lugar só: **`.nick/nick.conf` no diretório atual** (o
projeto alvo, de onde o script é rodado). O script imprime
`Configuração do projeto carregada de: <caminho>`. Só o diretório atual é olhado, não os
diretórios pais. Sem `.nick/nick.conf`, o script para antes de qualquer pergunta, mostrando o
comando que o cria (abaixo). Um `.nick.conf` antigo na raiz (sem o `.nick/nick.conf`) faz o
script parar com o comando de migração — veja "Migração (`.nick/`)" abaixo.

O exemplo completo é o arquivo gerado pelo `bin/nick-init`: ele traz todas as chaves aceitas,
com um comentário explicando cada uma. Uma linha preenchida fica assim:
`STACK_DESCRIPTION="Django, DRF, PostgreSQL"`.

Regra de formato: o arquivo **não é executado** — o script lê só linhas `CHAVE="valor"`
das chaves aceitas, com aspas duplas, sem aspas duplas dentro do valor e sem comentário no
fim da linha (comentário em linha própria, começando com `#`, pode). O valor é usado
literalmente (`$VAR`/`$(...)` não são expandidos). Qualquer outra linha é ignorada; uma
linha de chave aceita fora do formato (ex: `CHAVE=valor` sem aspas, `export CHAVE="valor"`
ou `CHAVE = "valor"`) é ignorada com um aviso mostrando o arquivo e o número da linha.

Duas regras valem além do formato:

- **Toda chave aceita precisa estar no arquivo**, mesmo as que o projeto não usa. Se faltar
  alguma, o script avisa no stderr, com o caminho do arquivo e as linhas a adicionar, e a
  chave ausente vale como vazia. Uma linha comentada ou com outro nome não conta.
- **As chaves `*_ENABLED` aceitam só `"true"`, `"false"` e `""`.** Qualquer outro valor (ex:
  `"TRUE"`, `"sim"`) mantém a chave no valor padrão dela (o comentário de cada chave no
  arquivo gerado pelo `bin/nick-init` diz qual é) e gera um aviso com o arquivo e o número da
  linha.

Os avisos não interrompem a execução. Quando uma chave nova é criada, as configurações que
já existem passam a receber o aviso de chaves ausentes, com a linha a adicionar.

- Pra criar a configuração, rode na raiz do projeto alvo:

  ```bash
  <caminho do nick_secrets>/bin/nick-init
  ```

  Ele cria a pasta `.nick/` inteira (abaixo) e o `.nick/nick.conf` com as chaves aceitas e
  comentários explicando cada uma, e mostra a estrutura na saída. Antes de criar, pode perguntar
  o valor de algumas chaves opcionais: a resposta vai pro arquivo, e Enter (ou Ctrl+D) deixa a
  chave vazia. As outras ficam no valor padrão: abra e preencha depois. Se o `.nick/nick.conf`
  já existir, pergunta antes de sobrescrever (responder N, ou fechar a entrada com Ctrl+D,
  cancela sem alterar nada, e aí nenhuma chave é perguntada). O destino é sempre o diretório
  atual, e o comando não aceita argumento.
- `./auto_scrum/auto_scrum.sh --requisitos-jail` mostra o que a jail precisa nesta máquina
  (ver [Sandbox (ai-jail)](#sandbox-ai-jail)) e sai, sem carregar configuração.
- Só `--requisitos-jail` é reconhecido — qualquer outra flag dá erro claro em vez de ser
  ignorada silenciosamente. As flags antigas de criar a configuração e de escolher o projeto
  saíram do `auto_scrum` (veja "Migração (`auto_scrum/projects/`)" abaixo): usadas, dão erro
  com o caminho do `bin/nick-init`.

#### Pasta `.nick/` do projeto alvo

Tudo o que o nick guarda no projeto alvo fica numa pasta só, na raiz dele:

```
.nick/
├── .gitignore    # versionado: ignora tudo em .nick/ menos ele e o nick.conf
├── nick.conf     # versionado: configuração do projeto
├── troca/        # não versionada: troca de arquivos com os agentes
└── docs/         # não versionada: plano, review e prints de cada ticket
    └── <ID>/     # ex: docs/SC-123/plan.md e docs/SC-123/review.md
```

- **O que é versionado:** só `.nick/nick.conf` e `.nick/.gitignore`. O `.gitignore` tem três
  linhas (`*`, `!.gitignore` e `!nick.conf`), então o `.gitignore` do projeto não precisa ser
  alterado. O nick cria `.gitignore`, `troca/` e `docs/` no `bin/nick-init` e, se faltar
  algum, ao confirmar o envio do prompt; cancelar o envio não cria nada.
  Um `.nick/.gitignore` que já exista, editado ou não, nunca é sobrescrito.
- **Troca de arquivos (`.nick/troca/`):** pra mostrar um arquivo ao agente (uma print, um
  anexo) ou receber o que ele gera pra você conferir (ex: um relatório). O prompt de toda
  etapa termina dizendo isso ao agente. Ela fica dentro do projeto porque, com a jail ligada,
  o agente não enxerga nada fora dele (ex: `~/Downloads`).
- **Docs de cada ticket (`.nick/docs/<ID>/`):** o Tech Leader grava o plano em `plan.md`, o
  Review grava o resultado em `review.md`, e Desenvolvimento e Review salvam ali os prints de
  validação. O `<ID>` é o ID do Jira digitado (ele não pode ter `/`, `..`, espaço nem
  caractere de controle, porque vira o nome da pasta). No Desenvolvimento e no Review, o
  plano padrão é `.nick/docs/<ID>/plan.md`.
- **Pra versionar os docs** (vale pro time inteiro, porque o `.nick/.gitignore` é
  versionado), acrescente ao `.nick/.gitignore`:

  ```
  !docs/
  !docs/**
  ```

  `!docs/` reabre a pasta e `!docs/**` reabre o que está dentro dela, inclusive as subpastas
  `<ID>/`, que o `*` voltaria a ignorar. `troca/` continua ignorada.

`.nick/nick.conf` é feito pra ser versionado **no repositório do projeto alvo**, junto com o
código que ele descreve, e compartilhado com o time. Como o conteúdo dele entra no prompt
enviado ao `claude`, revise mudanças nesse arquivo no PR como qualquer outro arquivo que
influencia o agente (ex: `CLAUDE.md`) — não ser executado não o torna inofensivo. Quem não
quer versionar a pasta no projeto alvo põe `.nick/` no `.git/info/exclude` do repositório dele
(fica só na sua máquina, sem mexer no `.gitignore` do time). Neste repositório, `.nick/` inteira
é gitignorada, pra nunca ser commitada aqui por engano. O mesmo cuidado vale pras chaves da jail do `.nick/nick.conf`
(`JAIL_ENABLED`, `JAIL_ALLOW_HOSTS`, `JAIL_FORWARD_PORTS`): desligar a jail num PR tira a jail de
todo o time, e cada host ou porta liberado amplia o acesso do agente (ver
[Sandbox (ai-jail)](#sandbox-ai-jail)).

**Migração (`.nick/`):** a configuração do projeto saiu de `.nick.conf` pra
`.nick/nick.conf`, e os planos saíram de `docs/plans/<ID>_<resumo>.md` pra
`.nick/docs/<ID>/plan.md`. O `.nick.conf` antigo não é mais lido: se ele existir sem o
`.nick/nick.conf`, o script para antes de qualquer pergunta, com o comando de migração. Há
dois caminhos, na raiz do projeto alvo:

- **mover o arquivo**, mantendo os valores; na execução seguinte, ao confirmar o envio, o nick
  cria o resto da pasta (`.gitignore`, `troca/` e `docs/`):

  ```bash
  mkdir -p .nick && mv .nick.conf .nick/nick.conf
  ```

- **rodar o `bin/nick-init`**: ele cria a pasta `.nick/` inteira com o `nick.conf` no padrão
  (todas as chaves, com os comentários) e não lê nem altera o antigo. No fim, avisa pra copiar
  os valores do antigo pro novo e apagar o antigo.

Faça commit do `.nick/nick.conf`, do `.nick/.gitignore` e da remoção do `.nick.conf` antigo
(se ele era versionado). Com os dois arquivos, vale o novo, e o script avisa que o antigo pode
ser apagado. Os planos de `docs/plans/` não são migrados: no Desenvolvimento e no Review,
quando `.nick/docs/<ID>/plan.md` não existe e há um `docs/plans/<ID>_*.md`, o script avisa o
caminho antes da pergunta do plano — é só informá-lo ali. Um `.nick/troca/.gitignore` antigo
pode continuar onde está.

**Migração (`auto_scrum/projects/`):** `auto_scrum/projects/<nome>.conf` não é mais lido, e o
`auto_scrum` não escolhe mais projeto nem cria configuração: ela vem só do `.nick/nick.conf`
do diretório atual, criado pelo `bin/nick-init`. Pra cada projeto, copie o arquivo pra `.nick/nick.conf`
na raiz do projeto (o formato é o mesmo — não rode o `bin/nick-init` no lugar, que criaria um
arquivo no padrão, sem os seus valores) e, na primeira execução confirmada, o nick cria o resto
da pasta. Os `auto_scrum/projects/<nome>.sh` mais antigos também têm o mesmo formato: copie do
mesmo jeito. Depois, apague o `auto_scrum/projects/` **antes** de atualizar o clone deste
repositório, porque ele deixou de ser ignorado pelo `.gitignore` e os arquivos (com dado de
cliente) apareceriam como candidatos a commit.

**Migração (`PRODUCTION_ENABLED`):** a pergunta de impacto em produção no prompt do PO
passou a depender da chave `PRODUCTION_ENABLED` e fica desligada por padrão. Configurações
criadas antes dela perdem a pergunta até ganharem
`PRODUCTION_ENABLED="true"`. Enquanto o arquivo carregado não tiver essa linha, o aviso de
chaves ausentes lista `PRODUCTION_ENABLED`, explicando que a pergunta está desligada; um
projeto sem produção usa `PRODUCTION_ENABLED="false"`, que mantém a pergunta desligada e
tira essa chave do aviso. Valores como `"TRUE"` ou `"sim"`, que antes desligavam a pergunta
em silêncio, agora geram o aviso de valor. Arquivos novos gerados pelo `bin/nick-init` já vêm
com todas as chaves.

## Sandbox (ai-jail)

As ferramentas do nick que abrem um agente de IA (hoje, o `auto_scrum`) podem rodá-lo dentro
do [ai-jail](https://github.com/akitaonrails/ai-jail), um sandbox que usa bubblewrap +
Landlock no Linux e `sandbox-exec` no macOS. Dentro da jail, o agente só escreve no
diretório do projeto; o resto do sistema fica somente leitura, e `~/.ssh`, `~/.gnupg`,
`~/.aws` e os dados de navegador ficam escondidos (o `$HOME` da jail é privado). Isso limita
o estrago de uma prompt injection ou de um erro do agente, principalmente na etapa de
Desenvolvimento, que roda em `--permission-mode auto`.

As credenciais da máquina também ficam fora: o token do GitHub (`GH_TOKEN`/`GITHUB_TOKEN` e o
`~/.config/gh`), o SSH (chaves e agente), AWS, kube, gcloud, a configuração e o socket do Docker
e o resto do ambiente do seu shell. O git local funciona normalmente dentro da jail (`status`,
`diff`, `log`, `commit`), e o `git fetch` de repositório público também. O que exige a sua
conta do GitHub (`git push`, `fetch` de repositório privado, `gh`, abrir PR) falha por falta de
credencial e fica com você, fora da jail: sem terminal, o git sai na hora com "could not read
Username"; num terminal, ele fica parado pedindo `Username for 'https://github.com':` até você
interromper. O nick avisa o agente disso.

Pra o projeto continuar rodando lá dentro, o nick monta sozinho, **somente leitura**, os
gerenciadores de versão que existirem no seu home: `~/.pyenv`, `~/.nvm`, `~/.rbenv`, `~/.asdf`,
`~/.local/share/mise`, `~/.local/share/uv/python`, `~/.sdkman` e `~/.volta` (sem eles, um venv
que aponta pro Python do pyenv quebra com "arquivo inexistente"), e também os navegadores do
Playwright (`~/.cache/ms-playwright`, ou o que estiver em `PLAYWRIGHT_BROWSERS_PATH`), pros
testes E2E — esses aparecem em `~/.ms-playwright`, com `PLAYWRIGHT_BROWSERS_PATH` apontando pra
lá. Nada de configuração ou credencial entra nessa lista, e você não precisa editar nada.
Dentro da jail, o sandbox do próprio Chromium não funciona: ele roda com `--no-sandbox`, que já
é o padrão do Playwright. O nick também avisa o agente (no system prompt do `claude`) de que
ele está na jail: o que ele enxerga, o que não alcança e que, se faltar algo, a primeira
hipótese é a jail — pra ele parar e te avisar, em vez de gastar tokens diagnosticando a
máquina.

Serviços da sua máquina em `localhost` (o banco do Docker que os testes usam, por exemplo)
ficam inalcançáveis de dentro da jail, que tem a própria rede. Pra liberar, liste as portas
na chave `JAIL_FORWARD_PORTS` da configuração do projeto, separadas por espaço:

```bash
JAIL_FORWARD_PORTS="54320 6379"
```

Só essas portas ficam acessíveis, e cada uma dá ao agente acesso total ao serviço dela. Como
o `.nick/nick.conf` é commitado com o projeto, o time inteiro herda a lista. Um valor fora do
formato (vírgula, porta 0 ou acima de 65535) faz a ferramenta parar com erro.

A rede da jail também é filtrada: além da lista padrão do ai-jail (a API do Claude, os
registries de pacotes e o GitHub), o nick libera sempre os MCPs ligados no projeto e a sua
**lista padrão**, em [`lib/jail/allow_hosts.txt`](lib/jail/allow_hosts.txt):
documentações de uso geral (Claude, AWS, Google Cloud, Python, Django/DRF, PostgreSQL, Rust,
MDN, React, OpenTofu etc.).
Pra incluir um host que vale pra todo projeto, acrescente uma linha nesse arquivo: um host por
linha, comentários com `#`, sem mexer no código nem nos testes (eles leem o arquivo e conferem
o formato). Outro site é recusado com "proxy refused the connection". O que é de um projeto
só vai na chave `JAIL_ALLOW_HOSTS`, separado por espaço:

```bash
JAIL_ALLOW_HOSTS="docs.djangoproject.com tailwindcss.com"
```

Cada host libera também os subdomínios dele e é mais um canal de saída pro agente. Use só o
nome do host: com `https://`, porta, caminho ou curinga (`*.`), a ferramenta para com erro.

É opt-in por projeto, pela chave `JAIL_ENABLED` da configuração do projeto (`.nick/nick.conf`).
Vazio ou `"false"` roda o agente direto, como antes. Com
`"true"`, a ferramenta confere logo no início se a jail funciona nesta máquina e, se não
funcionar, para com uma mensagem dizendo o que falta. Não existe fallback: com `"true"` o
agente nunca roda sem a jail.

Com a jail ligada, a chave `JAIL_CLIPBOARD` escolhe quanto do terminal e do clipboard a jail
libera. A cada execução, a ferramenta mostra o nível numa linha, logo no começo, assim que
carrega a configuração (antes de qualquer pergunta), e de novo antes da confirmação — por
exemplo, `⚠️ Jail (ai-jail): ativa | Landlock: completo | modo de clipboard médio`. O brando
aparece em vermelho no terminal (sem cor com `NO_COLOR` definida). O `Landlock` é a segunda
camada da jail (um recurso do kernel que confere cada acesso a arquivo, além do isolamento do
bubblewrap): `completo` é o normal; `parcial` (kernel mais antigo, sem parte das regras) e
`inativo` (kernel sem suporte ou Landlock desligado) deixam a jail só com o bubblewrap. O
ai-jail também mostra isso ao abrir, mas o `claude` limpa a tela em seguida.

| Nível | Copiar de dentro do `claude` | Ctrl+V no `claude` | O que o agente ganha |
|---|---|---|---|
| `"restrito"` | não | não | nada além da jail |
| `"medio"` (ou vazio, o padrão) | sim (`--terminal-passthrough`) | não | escrever no seu clipboard (trocar o que você copiou, por exemplo por um comando) e mandar sequências de controle direto pro terminal |
| `"brando"` | sim | sim (`--terminal-passthrough --display`) | o do médio e também **ler** o seu clipboard (senhas e tokens copiados enquanto ele roda) e abrir janelas na sua tela |

Em todos os níveis, cole com o botão direito → Colar. No médio, olhe o que vai colar antes de
colar num shell; no brando, não copie nada sensível enquanto o agente roda. No restrito, pra
levar um trecho pra fora, peça ao agente que o grave num arquivo do projeto, ou use o
`/export` do `claude`, e copie pelo editor. Qualquer outro valor faz a ferramenta parar com
erro, antes de qualquer pergunta: um erro de digitação nunca escolhe um nível sozinho.

### Requisitos (opcionais, só para `JAIL_ENABLED="true"`)

Primeiro, rode:

```bash
./auto_scrum/auto_scrum.sh --requisitos-jail
```

Ele mostra o sistema detectado, o que já está instalado (`[ok]`, com a versão do ai-jail), o
que falta (`[falta]`), o que precisa ser atualizado (`[atualizar]`) e o comando de cada item.
O nick não instala nada: os comandos são para você rodar.

- **ai-jail**, na versão 3.2.0 ou mais nova da série 3.x (o 2.x e o 4.x não são suportados: com
  outra versão, a ferramenta para logo no início, dizendo a versão encontrada e como
  atualizar). Confira com `ai-jail --version`. Pra instalar:
  - Arch e derivadas (AUR): `yay -S ai-jail-bin` (com outro helper do AUR, o pacote é o
    mesmo);
  - macOS: `brew tap akitaonrails/tap && brew install ai-jail`;
  - outras plataformas: `cargo install --locked ai-jail`, ou o binário dos Releases do
    GitHub (https://github.com/akitaonrails/ai-jail/releases).

  Pra atualizar, o mesmo comando da instalação, menos no macOS: `brew upgrade ai-jail`.
- **bubblewrap** (só Linux; o macOS usa o `sandbox-exec` do sistema):
  - Arch: `sudo pacman -S bubblewrap`;
  - Debian/Ubuntu: `sudo apt install bubblewrap`;
  - Fedora/RHEL: `sudo dnf install bubblewrap`;
  - outras distribuições: o pacote `bubblewrap` da distribuição.
- **Windows:** só via WSL 2, com o nick rodando dentro dele.

### Como ativar

1. Instale o que falta (acima).
2. Defina `JAIL_ENABLED="true"` na configuração do projeto.
3. Opcional, pra necessidades que o nick não cobre sozinho (o nick já monta as toolchains e os
   navegadores do Playwright, libera os MCPs do Jira e do Sentry, os hosts e as portas da
   configuração do projeto): a configuração global do ai-jail, `~/.config/ai-jail/config.toml`,
   que é sua (fica fora do repositório e vale pra todo projeto). Ela vale no que o nick não
   define na linha de comando. Ex: liberar, somente leitura, um diretório de fora do projeto e
   esconder do agente o `.env`:

   ```toml
   ro_maps = ["~/Projetos/libs-compartilhadas"]
   mask = [".env"]
   ```

   O que o nick fecha explicitamente (token do GitHub, SSH, as outras credenciais, a herança
   do ambiente) não abre por esse arquivo: a linha de comando vence. Como cada pessoa tem o
   seu, quem não configurar fica sem a liberação: prefira o que o nick já faz sozinho. O nick
   não lê, não gera e não altera esse arquivo. O `.ai-jail` na raiz do projeto e o
   `~/.ai-jail` são formatos do ai-jail 2.x: o 3.x os migra (e apaga) quando roda sem o nick, e,
   pelo nick, eles não valem.
4. Confira com `ai-jail --dry-run claude`, rodado na raiz do projeto alvo (mostra o que
   seria montado, sem gravar nada).

O nick sempre chama `ai-jail --no-save-config --no-status-bar --clean --agent-state
--toolchains --no-github --no-ssh --no-aws --no-kube --no-gcloud --no-docker-config --no-docker
--no-inherit-env [opções do JAIL_CLIPBOARD] [--map das toolchains] [--allow-host do MCP, do
JAIL_ALLOW_HOSTS e da lista padrão do nick] [--forward-port do JAIL_FORWARD_PORTS] -- claude
...`. São as únicas opções que o nick passa, todas na linha de comando:
- `--no-save-config`: sem ela, o ai-jail grava sozinho a configuração do projeto, com o comando
  inteiro — no caso do nick, o prompt, com o conteúdo de tickets e erros;
- `--no-status-bar`: tira a barra de status do ai-jail, que mostra o comando (o prompt de novo)
  e se sobrepõe à interface do `claude`, bagunçando o terminal;
- `--clean`: desde o 3.x, a primeira execução do `claude` num projeto abre a tela de aprovação
  do ai-jail ("Configure claude for this project"), cujo preset sugerido ("For developers")
  libera o token do GitHub. Com `--clean`, a tela não aparece e o ai-jail ignora o perfil que
  ela salva: o que vale é só a linha de comando do nick. Se você já salvou um perfil pela tela,
  ele fica em `~/.config/ai-jail/projects/` (um `.toml` por projeto) e só vale quando você roda
  o ai-jail sem o nick. Pra rever ou mudar, `ai-jail configure claude` na raiz do projeto; pra
  remover, apague o `.toml` dele. O nick não lê, não altera e não apaga esse perfil;
- `--agent-state`: monta o login e o estado do `claude` (`~/.claude`, `~/.claude.json`), pra
  ele abrir já logado;
- `--toolchains`: as ferramentas de dependência do próprio ai-jail: os caches dele (pip, npm,
  cargo etc.), graváveis e separados dos da sua máquina, mas guardados nela
  (`~/.local/share/ai-jail/cache/`) e compartilhados por todos os projetos e sessões da jail; e,
  somente leitura, toolchains como `~/.cargo/bin` e `~/.rustup`, quando existem;
- `--no-github`, `--no-ssh`, `--no-aws`, `--no-kube`, `--no-gcloud`, `--no-docker-config`,
  `--no-docker` e `--no-inherit-env`: fecham as credenciais e o ambiente (acima), mesmo que a
  sua configuração global do ai-jail os abra. O socket do Docker daria ao agente root na
  máquina;
- `--allow-host`: libera na rede da jail o MCP remoto que o projeto usa (`mcp.atlassian.com`,
  `auth.atlassian.com` e `api.media.atlassian.com` com `JIRA_ENABLED="true"`, e `mcp.sentry.dev`
  com `SENTRY_ENABLED="true"`), os hosts do
  `JAIL_ALLOW_HOSTS` e a lista padrão do nick, somados à lista padrão do ai-jail, que segue
  valendo.

Se você rodar o ai-jail à mão, sem o nick, ele abre a tela de aprovação e grava o que você
escolher em `~/.config/ai-jail/projects/`; revise o que fica aberto antes de salvar.

### O que a jail não protege

- O agente tem escrita no projeto inteiro, inclusive no `.git`, e os segredos dentro do
  projeto (ex: `.env`) continuam legíveis, a menos que a sua configuração global do ai-jail
  use `mask`/`deny_paths` (ver "Como ativar").
- A rede é filtrada, mas não fechada: a API do Claude, os registries de pacotes e a lista
  padrão do nick (`lib/jail/allow_hosts.txt`) ficam liberados, e cada host extra liberado
  (ex: o de um MCP ou do `JAIL_ALLOW_HOSTS`) é mais um canal de saída.
- O estado do `claude` (`~/.claude`, credenciais incluídas) é montado com escrita dentro da
  jail.
- Os caches de dependência da jail (`--toolchains`, acima) persistem entre as sessões e são os
  mesmos em todo projeto: um agente que for enganado num projeto pode deixar ali um pacote
  adulterado, que outro projeto vai instalar pela jail numa sessão seguinte. Pra zerar, apague
  `~/.local/share/ai-jail/cache/` fora da jail.
- O `github.com` está na rede da jail, mas sem credencial: o `git fetch` de repositório público
  funciona, e o `git push` (e o `fetch` de repositório privado) por HTTPS falha pedindo usuário
  e senha. Um token que o próprio agente achar no projeto (ex: num `.env`) passaria a valer.
  Por SSH, nada funciona (ver abaixo).
- Só um conjunto mínimo de variáveis de ambiente entra na jail, mas o que for repassado
  explicitamente (`env_pass` na configuração global do ai-jail) fica visível ao agente.

A lista de `deny` do Claude Code (regras no `settings.json`) é outro mecanismo, tratado em
outro ticket.

### Problemas comuns

- **`bwrap` ausente:** instale o bubblewrap (acima).
- **User namespaces bloqueados** (Ubuntu 24.04+, Debian 13+, com AppArmor): o `bwrap` falha ao
  criar o namespace. Libere com `sudo sysctl kernel.apparmor_restrict_unprivileged_userns=0` ou
  com um perfil AppArmor pro `bwrap`, conforme o README do ai-jail.
- **`bwrap` reprovado na validação de binário confiável:** o ai-jail só usa um `bwrap` com
  dono root e sem permissão de escrita pra grupo/outros; senão a verificação falha mesmo com
  tudo `[ok]` na lista de requisitos. Confira com `ls -l "$(command -v bwrap)"`. Dentro de um
  container ou sandbox sem root mapeado (o `bwrap` aparece com dono `nobody`/uid 65534), a
  jail não sobe: rode o nick fora dele.
- **Landlock indisponível** (kernel antigo ou sem o LSM ativo): o ai-jail segue sem ele,
  com uma camada a menos.
- **SSH, GPG e token do GitHub inacessíveis dentro da jail:** `git push`/`git pull` por SSH,
  `git push` por HTTPS, `gh` e commits assinados falham. Faça essas ações fora da jail. Num
  terminal, o `git push` por HTTPS fica parado em `Username for 'https://github.com':`:
  interrompa com Ctrl+C.
- **`network = true` na configuração global do ai-jail:** a verificação falha com "--network
  and --allow-host/--allow-private-host are mutually exclusive ... cannot be combined", porque o
  nick sempre filtra a rede com `--allow-host`. Tire a linha do
  `~/.config/ai-jail/config.toml`.
- **Versão do ai-jail não suportada:** a ferramenta para com a versão encontrada e a
  suportada (3.2.0 ou mais nova da série 3.x). Atualize com o comando do `--requisitos-jail`.
- **`claude` não encontrado dentro da jail:** o `$HOME` da jail é privado, então um `claude`
  instalado dentro do home (ex: `~/.local/bin`) pode não ser visível. Instale-o num caminho
  do sistema ou libere o diretório dele com `ro_maps` na configuração global do ai-jail.
- **Serviço da máquina em `localhost` inacessível** (banco, servidor de desenvolvimento): a
  jail tem a própria rede, e o `localhost` lá dentro não é o da sua máquina. Libere a porta
  com `JAIL_FORWARD_PORTS` na configuração do projeto (acima) — ex: `JAIL_FORWARD_PORTS="54320"`
  pro PostgreSQL do Docker que os testes usam.
- **O agente não acha um arquivo de fora do projeto** (ex: uma print em `~/Downloads`): a
  jail só mostra o projeto. Copie o arquivo pra `.nick/troca/` (ver
  [Pasta `.nick/` do projeto alvo](#pasta-nick-do-projeto-alvo)).
- **Ferramenta instalada no home não encontrada** (fora dos gerenciadores de versão que o
  nick monta, acima): o home da jail é privado. O agente avisa qual caminho faltou; abra um
  ticket no nick pra avaliar incluí-lo na lista.
- **MCP (Jira, Sentry) sem conexão:** a rede da jail só libera, por padrão, a API do Claude,
  os registries de pacotes e o GitHub. Os MCPs remotos oficiais o nick já libera sozinho
  (`mcp.atlassian.com`, `auth.atlassian.com` e `api.media.atlassian.com` com
  `JIRA_ENABLED="true"`, `mcp.sentry.dev` com `SENTRY_ENABLED="true"`); confira se a chave do
  projeto está em `"true"`. Faça o login OAuth do MCP (`/mcp` no `claude`) fora da jail: lá
  dentro o navegador não abre. A renovação do token, sozinha e sem novo login, funciona dentro
  da jail. Outro
  servidor remoto (Jira ou Sentry self-hosted) você libera com o host dele em
  `JAIL_ALLOW_HOSTS`. Um MCP local que sobe via `npx`/`uvx` precisa também dos diretórios de
  cache dele (`rw_maps` na configuração global do ai-jail, `~/.config/ai-jail/config.toml`).
- **Documentação ou site recusado** ("proxy refused the connection" no WebFetch): a jail só
  libera a lista acima. Adicione o host em `JAIL_ALLOW_HOSTS` (ex:
  `JAIL_ALLOW_HOSTS="docs.celeryq.dev"`) ou, se vale pra todo projeto, em
  `lib/jail/allow_hosts.txt`. O agente avisa qual host faltou.
- **Ctrl+V não cola dentro da jail:** o Ctrl+V do `claude` lê o clipboard direto do sistema,
  pelo socket do Wayland/X11, que a jail só abre no nível `"brando"` do `JAIL_CLIPBOARD`. Nos
  outros níveis, cole pelo terminal, com o botão direito → Colar. O Shift+Insert não serve: no
  terminal do VS Code no Linux, ele cola a seleção primária (o último texto selecionado com o
  mouse), e não o que você copiou.
- **Não consigo copiar de dentro da jail:** é o nível `"restrito"` do `JAIL_CLIPBOARD`: o
  ai-jail filtra o que o programa escreve no terminal, e o filtro barra a sequência (OSC 52)
  com que o `claude` copia. A seleção do próprio terminal também não serve, porque o `claude`
  controla o mouse (é o que faz a rolagem funcionar). Use `"medio"` (o padrão), aceitando o
  risco descrito acima, ou leve o trecho por um arquivo do projeto ou pelo `/export` do
  `claude`.
- **Windows:** só via WSL 2.

## Testes

Na raiz do repositório:

```bash
make test
```

Roda todas as suítes de teste, uma de cada vez, e sai com código 0 só se todas passarem; com
falha, o resumo no fim lista as suítes que falharam. Uma suíte é qualquer `test_*.sh` direto
num diretório `tests/` (fora de diretórios ocultos), então uma suíte nova entra sem mexer no
`Makefile`. Sem `make`, o mesmo runner roda com `bash tests/run_all.sh`, e cada suíte também
pode rodar sozinha, da raiz, com `bash <caminho da suíte>`.

O `make test` também roda a suíte Rust do programa `nick` (`nick/tests/test_cargo.sh`:
`cargo fmt --check`, `cargo clippy` e `cargo test`), então ele exige o `cargo` no PATH. Sem o
`cargo`, essa suíte falha com uma mensagem que diz o que instalar.

O `make test` também confere as licenças das dependências do `nick`
(`nick/tests/test_licenses.sh`, com o `cargo-deny` e a lista de licenças aceitas em
`nick/deny.toml`), então ele exige o `cargo-deny` na versão fixada pelo projeto. Sem ele, ou
numa versão diferente, essa suíte falha pedindo o `make dev-deps`, que instala as ferramentas
de desenvolvimento (ver a seção "Para desenvolver" do [`INSTALL.md`](INSTALL.md)).

## Licença

O nick é software livre, distribuído sob a GNU General Public License versão 3, e só essa
versão (`GPL-3.0-only`). O texto integral está no [`LICENSE`](LICENSE).

```
Copyright (C) 2026 Mozart Pinho
```

As dependências do `nick` só podem ter licenças compatíveis com a GPL-3.0: a lista das aceitas
fica em `nick/deny.toml`, e o `make test` confere.

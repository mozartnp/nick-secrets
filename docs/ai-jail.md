# Sandbox (ai-jail)

## Requisitos

Só para os projetos com `JAIL_ENABLED="true"` no `.nick/nick.conf`, que rodam o agente dentro
do sandbox [ai-jail](https://github.com/akitaonrails/ai-jail). A jail precisa do **ai-jail** e,
no Linux, do **bubblewrap** (`bwrap`). O nick não instala nada: rode você mesmo o comando do
seu sistema.

| Sistema | ai-jail | bubblewrap |
| --- | --- | --- |
| Arch | `yay -S ai-jail-bin` (AUR; com outro helper do AUR, o pacote é o mesmo) | `sudo pacman -S bubblewrap` |
| Debian/Ubuntu | `cargo install --locked ai-jail` | `sudo apt install bubblewrap` |
| Fedora/RHEL | `cargo install --locked ai-jail` | `sudo dnf install bubblewrap` |
| Outra distribuição Linux | `cargo install --locked ai-jail` | o pacote `bubblewrap` da sua distribuição |
| macOS | `brew tap akitaonrails/tap && brew install ai-jail` | não precisa |
| Outro sistema (Windows) | não suportado: use o WSL 2 e rode o nick dentro dele | — |

No Linux, em vez do `cargo install`, dá para baixar o binário pronto dos Releases:
<https://github.com/akitaonrails/ai-jail/releases>.

**Versão suportada do ai-jail:** 3.2.0 ou mais nova da série 3.x. Para atualizar, rode de novo o
comando de instalação do seu sistema (no macOS, `brew upgrade ai-jail`).

Para resolver falhas do bubblewrap e bloqueios do AppArmor, consulte o
[FAQ](../FAQ.md#sandbox-ai-jail).

**Para conferir**, depois de instalar, rode na raiz do projeto alvo (não grava nada):

```bash
ai-jail --dry-run claude
```

**O nick avisa:** ao abrir, ele confere a jail desta máquina. Se faltar o ai-jail ou o bwrap,
ou se o ai-jail estiver fora da versão suportada, a barra de baixo mostra o sistema detectado, o
que falta e o comando para instalar. Num projeto com a jail ligada e quebrada, o nick também não
abre o agente e mostra o erro, com a mesma lista.

## Como ativar

1. Instale os [requisitos](#requisitos).
2. No projeto, pressione `c` e defina `JAIL_ENABLED="true"` em `.nick/nick.conf`.
   Ao abrir um agente, o nick verifica a jail e interrompe a abertura se ela falhar.
3. Opcional, pra necessidades que o nick não cobre sozinho (o nick já monta as toolchains e os
   navegadores do Playwright, libera os MCPs do Jira e do Sentry, os hosts e as portas da
   configuração do projeto): a configuração global do ai-jail, `~/.config/ai-jail/config.toml`,
   que é sua (fica fora do repositório e vale pra todo projeto). Ela vale no que o nick não
   define na linha de comando. Ex: liberar, somente leitura, uma pasta que não é projeto do nick e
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

### Ler outro projeto (somente leitura)

No nó do projeto A, pressione `l` e escolha outro projeto B do mesmo módulo com ↑/↓ ou
`j`/`k`. Enter ou Espaço alterna a ligação. Para ligar, leia o aviso em vermelho e confirme
com `s` ou `S`. A marca `[x]` indica que A pode ler B. Para desligar, pressione Enter ou
Espaço outra vez. Esc fecha a lista.

A ligação vale só nesta máquina, em uma direção, para Claude e Codex em todas as etapas,
a partir da próxima abertura ou retomada com a jail ligada. Agentes em execução continuam
como estavam. O nick guarda a ligação no banco local porque os caminhos variam entre máquinas
e a equipe compartilha o `nick.conf`. Remover um dos cadastros desfaz a ligação.

O nick recusa o próprio projeto, pastas que contêm A ou ficam dentro de A, o diretório
pessoal, pastas que o contêm e caminhos com `:`. Se B sumir, deixar de ser diretório ou
mudar de caminho canônico (por exemplo, virar um link simbólico), o nick avisa e abre o
agente sem B. Na repetição controlada, use o caminho absoluto, pois o repositório temporário
pode ficar em outra pasta.

### Opções do ai-jail

O nick sempre chama `ai-jail --no-save-config --no-status-bar --clean --agent-state
--toolchains --no-github --no-ssh --no-aws --no-kube --no-gcloud --no-docker-config --no-docker
--no-inherit-env [opções do JAIL_CLIPBOARD] [--map das toolchains e --map/--env do Playwright] [--allow-host do MCP, do
JAIL_ALLOW_HOSTS e da lista padrão do nick] [--forward-port do JAIL_FORWARD_PORTS] [--map de cada projeto ligado válido] -- <motor>
...`. O nick também passa um `--map` somente leitura para as regras ao abrir o
[Codex](motores.md#codex). As opções têm os seguintes efeitos.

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
  ele abrir já logado. O ai-jail também monta o estado do Codex quando ele é o motor escolhido;
- `--toolchains`: as ferramentas de dependência do próprio ai-jail: os caches dele (pip, npm,
  cargo etc.), graváveis e separados dos da sua máquina, mas guardados nela
  (`~/.local/share/ai-jail/cache/`) e compartilhados por todos os projetos e sessões da jail; e,
  somente leitura, toolchains como `~/.cargo/bin` e `~/.rustup`, quando existem;
- `--no-github`, `--no-ssh`, `--no-aws`, `--no-kube`, `--no-gcloud`, `--no-docker-config`,
  `--no-docker` e `--no-inherit-env`: fecham as credenciais e o ambiente (acima), mesmo que a
  sua configuração global do ai-jail os abra. O socket do Docker daria ao agente root na
  máquina;
- `--map` monta as toolchains e os navegadores do Playwright somente leitura.
  `--env` aponta `PLAYWRIGHT_BROWSERS_PATH` para o caminho montado.
- `--forward-port` encaminha as portas listadas em `JAIL_FORWARD_PORTS`.
- `--allow-host`: libera na rede da jail o MCP remoto que o projeto usa (`mcp.atlassian.com`,
  `auth.atlassian.com` e `api.media.atlassian.com` com `JIRA_ENABLED="true"`, e `mcp.sentry.dev`
  com `SENTRY_ENABLED="true"`), os hosts do
  `JAIL_ALLOW_HOSTS` e a lista padrão do nick, somados à lista padrão do ai-jail, que segue
  valendo.

Se você rodar o ai-jail à mão, sem o nick, ele abre a tela de aprovação e grava o que você
escolher em `~/.config/ai-jail/projects/`; revise o que fica aberto antes de salvar.

## O que o agente acessa

Os agentes de IA que o nick abre (hoje, os das etapas do `auto_scrum`) podem rodar dentro
do [ai-jail](https://github.com/akitaonrails/ai-jail), um sandbox que usa bubblewrap +
Landlock no Linux e `sandbox-exec` no macOS. Dentro da jail, o agente só escreve no
diretório do projeto; o resto do sistema fica somente leitura, e `~/.ssh`, `~/.gnupg`,
`~/.aws` e os dados de navegador ficam escondidos (o `$HOME` da jail é privado). Isso limita
o estrago de uma prompt injection ou de um erro do agente, principalmente na etapa de
Desenvolvimento, que roda em `--permission-mode auto`.

Cada projeto ligado aparece somente para leitura no mesmo caminho absoluto da máquina.
Se A e B forem irmãos, o agente em A também pode ler `../B`. O Claude pode pedir permissão
para ler fora da pasta atual.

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

## Rede e portas

Serviços da sua máquina em `localhost` (o banco do Docker que os testes usam, por exemplo)
ficam inalcançáveis de dentro da jail, que tem a própria rede. Pra liberar, liste as portas
na chave `JAIL_FORWARD_PORTS` da configuração do projeto, separadas por espaço:

```bash
JAIL_FORWARD_PORTS="54320 6379"
```

Só essas portas ficam acessíveis, e cada uma dá ao agente acesso total ao serviço dela. Como
o `.nick/nick.conf` é commitado com o projeto, o time inteiro herda a lista. Um valor fora do
formato (vírgula, porta 0 ou acima de 65535) faz o nick recusar o agente com erro.

A rede da jail também é filtrada: além da lista padrão do ai-jail (a API do Claude, os
registries de pacotes e o GitHub), o nick libera sempre os MCPs ligados no projeto e a sua
**lista padrão**, em [`nick/src/jail/allow_hosts.txt`](../nick/src/jail/allow_hosts.txt):
documentações de uso geral (Claude, AWS, Google Cloud, Python, Django/DRF, PostgreSQL, Rust,
MDN, React, OpenTofu etc.).
Pra incluir um host que vale pra todo projeto, acrescente uma linha nesse arquivo: um host por
linha, comentários com `#`, sem mexer no código nem nos testes. A lista vai embutida no
binário, então **mudar a lista padrão exige recompilar** (`make install`); um host inválido nela
nem compila. Outro site é recusado com "proxy refused the connection". O que é de um projeto
só vai na chave `JAIL_ALLOW_HOSTS`, separado por espaço, que **não exige recompilar**: ela é
lida a cada abertura do agente:

```bash
JAIL_ALLOW_HOSTS="docs.djangoproject.com tailwindcss.com"
```

Cada host libera também os subdomínios dele e é mais um canal de saída pro agente. Use só o
nome do host: com `https://`, porta, caminho ou curinga (`*.`), o nick recusa o agente com erro.

## Clipboard

Com a jail ligada, a chave `JAIL_CLIPBOARD` escolhe quanto do terminal e do clipboard a jail
libera. A cada agente, o nick mostra o nível numa linha na prévia do prompt, antes da
confirmação, e de novo no topo do terminal do agente — por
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
`/export` do `claude`, e copie pelo editor. Qualquer outro valor faz o nick recusar o agente com
erro: um erro de digitação nunca escolhe um nível sozinho.

## Limites de acesso

- A ligação expõe todo o conteúdo de B, inclusive segredos em `.env`, `*.tfstate` e
  `*.tfvars`. Só ligue projetos cujo conteúdo o agente possa ler. Arquivos podem conter
  instruções maliciosas. O nick orienta o agente a tratar esse conteúdo como dados e a
  registrar mudanças pedidas em B no relatório final, para o usuário aplicar.

- O agente tem escrita no projeto inteiro, inclusive no `.git`, e os segredos dentro do
  projeto (ex: `.env`) continuam legíveis, a menos que a sua configuração global do ai-jail
  use `mask`/`deny_paths` (ver "Como ativar").
- A rede é filtrada, mas não fechada: a API do Claude, os registries de pacotes e a lista
  padrão do nick (`nick/src/jail/allow_hosts.txt`) ficam liberados, e cada host extra liberado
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
  O acesso por SSH também exige que você rode o Git fora da jail.
- Só um conjunto mínimo de variáveis de ambiente entra na jail, mas o que for repassado
  explicitamente (`env_pass` na configuração global do ai-jail) fica visível ao agente.

As regras de permissão do nick continuam valendo para os agentes dentro e fora da jail.

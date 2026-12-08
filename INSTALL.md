# Instalar o nick

Este guia é para quem nunca usou o nick. No fim, você terá o comando `nick` disponível em
qualquer terminal, sem `sudo` e sem precisar abrir a pasta do repositório para usá-lo.

## 1. Requisitos

Instale antes:

- **git**, **make** e **bash** (na maioria das distribuições já vêm instalados): o
  `make install` e o `make uninstall` são scripts bash. O nick instalado não precisa do bash.
- **Rust**, pelo [rustup](https://rustup.rs). O `make install` usa o `cargo` para compilar o
  nick.
- **Claude Code** ([`claude`](https://claude.ai/code)) no `PATH`: é ele que o nick abre como
  agente.
- Opcional: **Codex** ([`codex`](https://developers.openai.com/codex)) no `PATH`, só para abrir
  agentes com o motor Codex. Veja a seção [Agentes Codex (opcional)](#agentes-codex-opcional),
  abaixo.
- Opcional: **ai-jail** e **bubblewrap** (`bwrap`), só para rodar o agente dentro do sandbox
  (`JAIL_ENABLED="true"` no projeto). Os comandos de instalação de cada sistema estão na seção
  [Requisitos da jail (opcional)](#requisitos-da-jail-opcional), abaixo.

Se faltar algum deles, o nick abre do mesmo jeito e avisa na barra de baixo o que falta e o que
deixa de funcionar.

## 2. Baixar e instalar

```bash
git clone https://github.com/mozartnp/nick-secrets.git
cd nick-secrets
make install
```

O `make install` compila o nick e instala:

- o programa em `~/.local/bin/nick`, com tudo de que ele precisa embutido;
- um manifesto em `~/.local/share/nick/`, com a lista do que foi instalado, para o
  `make uninstall`.

Para instalar em outro lugar, passe o prefixo: `make install PREFIX=/outro/lugar` (o programa
vai para `/outro/lugar/bin/nick`).

Depois de instalado, o nick não depende mais da pasta do repositório: você pode movê-la ou
apagá-la. Para atualizar ou desinstalar (seções 6 e 7), você vai precisar de um clone de novo
(pode ser um novo: `git clone ...` e, dentro dele, `make install` ou `make uninstall`).

## 3. Pôr o nick no PATH

Se o `~/.local/bin` não estiver no seu `PATH`, o `make install` avisa no fim e mostra a linha a
acrescentar:

- **bash/zsh:** acrescente ao `~/.bashrc` (ou ao `~/.zshrc`) a linha
  `export PATH="$HOME/.local/bin:$PATH"`;
- **fish:** rode `fish_add_path ~/.local/bin`.

Abra um terminal novo e confira com `nick --version`. A saída mostra a versão e o commit de onde
o nick foi compilado (ex: `nick 0.1.0 (commit abc1234)`). A mesma informação aparece na tela
"Configurações" do nick.

## 4. Usar

Rode `nick` em qualquer terminal. As teclas de cada tela aparecem no rodapé. Para o primeiro
uso, veja a seção [O programa `nick`](README.md#o-programa-nick) do README.

## 5. Onde ficam os seus dados

Os dados ficam fora da instalação, em `~/.local/state/nick/` (ou em `$XDG_STATE_HOME/nick/`,
se você usa essa variável):

- `nick.db`: o banco (projetos, tickets e agentes);
- `logs/<projeto>-<número>/`: os prompts enviados aos agentes, uma pasta por projeto.

O nick instalado e um nick rodado da pasta do repositório (`cargo run`) usam o mesmo banco. Se
um nick mais novo já atualizou o banco, um mais velho se recusa a abri-lo, sem alterar nada, e
pede para você atualizar.

## 6. Atualizar

Na pasta do repositório:

```bash
git pull && make install
```

A instalação nova substitui a anterior. Os dados (seção 5) continuam onde estão.

## 7. Desinstalar

Na pasta do repositório:

```bash
make uninstall
```

(Use o mesmo `PREFIX` da instalação, se você passou um.) Saem só os arquivos que o
`make install` instalou, inclusive os de uma instalação feita por uma versão antiga do nick.
Ficam:

- o banco e os logs (seção 5): apague `~/.local/state/nick/` à mão se não quiser mais;
- qualquer arquivo que você mesmo tenha posto dentro de `~/.local/share/nick/` (o
  `make uninstall` avisa quais pastas manteve por isso).

## Requisitos da jail (opcional)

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

**AppArmor:** o Ubuntu 24.04+ e o Debian 13+ podem bloquear os user namespaces sem privilégio
de que o bubblewrap precisa. Os problemas comuns e a saída estão na seção
[Sandbox (ai-jail)](README.md#sandbox-ai-jail) do README.

**Para conferir**, depois de instalar, rode na raiz do projeto alvo (não grava nada):

```bash
ai-jail --dry-run claude
```

**O nick avisa:** ao abrir, ele confere a jail desta máquina. Se faltar o ai-jail ou o bwrap,
ou se o ai-jail estiver fora da versão suportada, a barra de baixo mostra o sistema detectado, o
que falta e o comando para instalar. Num projeto com a jail ligada e quebrada, o nick também não
abre o agente e mostra o erro, com a mesma lista.

## Agentes Codex (opcional)

Ao abrir um agente, o nick pergunta o motor: **Claude** (o padrão) ou **Codex**. O Claude
continua obrigatório; o Codex só é preciso para os agentes Codex. Sem o `codex` no `PATH`, a
barra de baixo não acusa nada, e só a escolha do Codex é recusada.

1. Instale o Codex CLI pelo guia oficial: <https://developers.openai.com/codex>.
2. Faça o login uma vez, fora do nick: `codex login`. Com a jail ligada, o agente usa esse mesmo
   login (a pasta `~/.codex` é montada na jail).
3. Confira a versão: `codex --version`. O nick exige a **0.174.0 ou mais nova** e recusa abrir o
   agente com uma versão menor ou que ele não consiga ler.

O nick grava as próprias regras de permissão (deny e ask) em `~/.codex/rules/nick.rules` (ou em
`$CODEX_HOME/rules/`; o `CODEX_HOME`, se usado, tem de ser um caminho absoluto) a cada abertura sem
a jail. Com a jail, elas ficam somente leitura dentro
dela. Os outros arquivos de `~/.codex/rules/` não são tocados.

**MCPs do Jira e do Sentry.** Num projeto com `JIRA_ENABLED="true"` ou `SENTRY_ENABLED="true"`, o
agente Codex recebe o MCP correspondente. O login de cada MCP é feito uma vez, fora do nick e fora da
jail, e vale também dentro dela:

```bash
codex mcp login jira -c mcp_servers.jira.url="https://mcp.atlassian.com/v2/mcp" -c mcp_oauth_credentials_store="file"
codex mcp login sentry -c mcp_servers.sentry.url="https://mcp.sentry.dev/mcp" -c mcp_oauth_credentials_store="file"
```

O login fica em `~/.codex/.credentials.json`, e o Codex renova o token sozinho quando ele vence.

Se o projeto tiver uma pasta `.codex/`, o Codex pergunta se você confia nela. Ao confiar, a
configuração e os hooks dela passam a valer. O nick não responde por você.

## Para desenvolver

Só para quem vai mexer no código do nick e rodar os testes (`make test`), não para quem só
instala. Uma vez por máquina, na pasta do repositório:

```bash
make dev-deps
```

Ele instala, com o `cargo install`, as ferramentas de desenvolvimento na versão fixada em
`install/dev_deps.txt`: hoje o **cargo-deny**, que confere as licenças das dependências do
nick. Uma ferramenta que já está na versão fixada não é reinstalada. O `make test` exige essa
versão: sem ela, a suíte das licenças falha e pede o `make dev-deps` de novo (por exemplo,
depois de um `git pull` que mudou a lista).

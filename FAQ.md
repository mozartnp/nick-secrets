# Perguntas frequentes

## Sandbox (ai-jail)

- **`bwrap` ausente:** instale o bubblewrap conforme os [requisitos](docs/ai-jail.md#requisitos).
- **User namespaces bloqueados** (Ubuntu 24.04+, Debian 13+, com AppArmor): o `bwrap` falha ao
  criar o namespace. Libere com `sudo sysctl kernel.apparmor_restrict_unprivileged_userns=0` ou
  com um perfil AppArmor pro `bwrap`, conforme a [documentação do ai-jail](https://github.com/akitaonrails/ai-jail).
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
- **Versão do ai-jail não suportada:** o nick não abre o agente e mostra a versão encontrada e
  a suportada. Atualize com o comando que ele mostra ou consulte os
  [requisitos](docs/ai-jail.md#requisitos).
- **`claude` ou `codex` não encontrado dentro da jail:** o `$HOME` da jail é privado. Um motor
  instalado dentro do home (ex: `~/.local/bin`) pode não ser visível. Instale-o num caminho
  do sistema ou libere o diretório dele com `ro_maps` na configuração global do ai-jail.
- **Serviço da máquina em `localhost` inacessível** (banco, servidor de desenvolvimento): a
  jail tem a própria rede, e o `localhost` lá dentro não é o da sua máquina. Libere a porta
  com `JAIL_FORWARD_PORTS`. Por exemplo, use `JAIL_FORWARD_PORTS="54320"` para o
  PostgreSQL do Docker. Veja [Rede e portas](docs/ai-jail.md#rede-e-portas).
- **O agente não acha um arquivo de fora do projeto** (ex: uma print em `~/Downloads`): a
  jail só mostra o projeto. Copie o arquivo pra `.nick/troca/` (ver
  [Configuração do projeto](README.md#configuração-do-projeto)).
- **Ferramenta instalada no home não encontrada** (fora dos gerenciadores de versão que o
  nick monta), confira quais diretórios entram no [home privado](docs/ai-jail.md#o-que-o-agente-acessa).
  O agente avisa qual caminho faltou.
- **MCP (Jira, Sentry) sem conexão.** Confira a configuração e o login no
  [guia do Claude](docs/motores.md#mcps-do-jira-e-do-sentry) ou no
  [guia do Codex](docs/motores.md#mcps-do-jira-e-do-sentry-1). O token pode ser renovado
  de dentro da jail. Para um servidor remoto próprio, coloque o host em `JAIL_ALLOW_HOSTS`.
  Um MCP local que sobe via `npx` ou `uvx` precisa também de acesso aos diretórios de cache.
  Configure `rw_maps` em `~/.config/ai-jail/config.toml`.
- **Documentação ou site recusado** ("proxy refused the connection" no WebFetch): o agente avisa qual host faltou.
  Consulte as listas de [Rede e portas](docs/ai-jail.md#rede-e-portas) para liberá-lo para
  o projeto ou adicioná-lo ao binário.
- **Ctrl+V não cola dentro da jail:** o Ctrl+V do `claude` lê o clipboard direto do sistema,
  pelo socket do Wayland/X11, que a jail só abre no nível `"brando"` do `JAIL_CLIPBOARD`. Nos
  outros níveis, cole pelo terminal, com o botão direito → Colar. O Shift+Insert não serve: no
  terminal do VS Code no Linux, ele cola a seleção primária (o último texto selecionado com o
  mouse), e não o que você copiou.
- **Não consigo copiar de dentro da jail:** é o nível `"restrito"` do `JAIL_CLIPBOARD`: o
  ai-jail filtra o que o programa escreve no terminal, e o filtro barra a sequência (OSC 52)
  com que o `claude` copia. A seleção do próprio terminal também não serve, porque o `claude`
  controla o mouse (é o que faz a rolagem funcionar). Use `"medio"` (o padrão), aceitando o
  acesso descrito em [Clipboard](docs/ai-jail.md#clipboard), ou leve o trecho por um arquivo
  do projeto ou pelo `/export` do `claude`.

## O comando nick não aparece no PATH

Confira se o diretório `bin` do prefixo de instalação está no PATH do seu shell e abra
outro terminal para rodar `nick --version`. Veja [Instalação](README.md#instalação).

## Um motor não aparece ao abrir agente

Basta ter pelo menos um motor no PATH, Claude ou Codex. No módulo, pressione `c` e confira
**Motores ativos** em **Configurações**. Se o motor foi desativado, use `c` para Claude ou
`x` para Codex. No modo automático (`a`), só aparecem os programas encontrados ao iniciar.
Confira `claude --version` ou `codex --version` no terminal em que abre o Nick. Se precisar,
siga o [guia de motores](docs/motores.md) e reabra o Nick após ajustar o PATH.

## O Codex não abre ou pede login no MCP

Confira a versão, o login e a autenticação de cada MCP no [guia do Codex](docs/motores.md#codex).

## Ctrl+\ divide o editor no VS Code

O atalho padrão entre a lista e o terminal é `Ctrl+\`. Para trocar, abra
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

# Nick Secrets

O **Nick** é um projeto para ajudar você a usar agentes de IA em projetos de software.
Na interface de terminal, você acompanha tickets e agentes, preenche os dados de cada etapa
e confere o prompt que o Nick monta antes de abrir a conversa.

![Na TUI do nick, o operador seleciona um ticket, escolhe a etapa e o motor, confirma o prompt e abre o agente no terminal embutido.](docs/nick-primeiro-uso.gif)

O **auto_scrum** organiza o trabalho em um fluxo inspirado no Scrum, com agentes de IA
atuando em cada etapa. O **PO** avalia o pedido e ajuda a definir o ticket. O **Tech Leader**
planeja a implementação, o agente de **Desenvolvimento** executa o plano e o de **Review**
revisa o resultado. Você decide quando iniciar cada etapa.

## Instalação

- Para instalar a partir de um clone, tenha **Git**, **Make**, **Bash** e **Rust/Cargo**
  (por exemplo, via [rustup](https://rustup.rs)).
- Para abrir agentes, instale pelo menos um motor no PATH e faça login nele.
  Escolha [Claude Code](docs/motores.md#claude) ou [Codex CLI](docs/motores.md#codex).
  No módulo, pressione `c` para definir os motores ativos e o preferido em **Configurações**
  para todos os projetos. Em cada projeto, você pode definir [modelo e esforço por etapa](docs/motores.md#modelo-e-esforço-por-etapa).
- Para preencher campos longos, o nick usa o editor de `$EDITOR` ou, se estiver vazio,
  o `nano`. O valor aceita argumentos, por exemplo `EDITOR="code -w"`.
- Para isolar agentes por projeto, use o [sandbox ai-jail](#sandbox-ai-jail).

```bash
git clone https://github.com/mozartnp/nick-secrets.git
cd nick-secrets
make install
```

O comando compila o nick, instala o binário em `~/.local/bin/nick` e grava o manifesto
de instalação em `~/.local/share/nick/`. Você pode usar o binário de qualquer pasta depois
de mover ou apagar o clone.

Para instalar em outro local, use `make install PREFIX=/outro/lugar`. Nesse caso, use
`/outro/lugar/bin` ao configurar o PATH. Para o prefixo padrão:

- **Bash ou Zsh.** Acrescente `export PATH="$HOME/.local/bin:$PATH"` ao `~/.bashrc` ou
  `~/.zshrc`, respectivamente.
- **Fish.** Rode `fish_add_path ~/.local/bin`.

Abra outro terminal e rode `nick --version`. A saída mostra a versão e o commit da compilação.

## Primeiro uso

1. Rode `nick`. Selecione o módulo **auto_scrum** com as setas e pressione `a`
   (**adicionar projeto**). Digite o caminho da pasta do projeto e confirme com `Enter`.
2. Se a pasta ainda estiver sem configuração, escolha **Criar configuração** e pressione
   `Enter`. Preencha os campos se precisar, use `Tab` para chegar a **Salvar** e pressione
   `Enter`. Isso cadastra o projeto e cria `.nick/nick.conf` na raiz dele.
3. No projeto, pressione `a` (**novo ticket**). Preencha o título e, se tiver, o ID do Jira.
   Use `Tab` para trocar de campo e `Enter` para confirmar. Para usar um ticket existente,
   abra o projeto com `→` ou `Enter` e selecione o ticket com as setas.
4. No ticket, pressione `g` (**abrir agente**). Escolha o papel, por exemplo **PO**,
   e depois o tipo, por exemplo **Criar ticket**. Escolha o motor e selecione **Sessão nova**. Em cada
   escolha, use `↑`/`↓` e `Enter`.
5. No formulário de **PO - Criar ticket**, preencha o título e use `Tab` para ir à
   descrição. Pressione `Enter` para abrir o editor, escreva a descrição, salve e saia.
   De volta ao título, pressione `Enter` (**confirmar**) para abrir a prévia do prompt.
   Confira a prévia e pressione `s` (**enviar**) para abrir o agente no terminal embutido.
   Use `Ctrl+\` para alternar o foco entre o terminal e a árvore. O rodapé mostra as teclas
   disponíveis em cada tela.

## Configuração do projeto

Selecione o projeto e pressione `c` para criar, editar ou atualizar `.nick/nick.conf`.
O formulário e os comentários do arquivo gerado descrevem as chaves aceitas e seus padrões.
A configuração guarda a stack e as opções do projeto e pode ser compartilhada com o time.

A pasta `.nick/` fica na raiz do projeto. Ela contém a configuração, o `.gitignore` da
pasta, `troca/` para passar arquivos aos agentes e `docs/<ID>/` para os planos, reviews e
prints de cada ticket. Por padrão, o `.gitignore` gerado permite versionar apenas ele mesmo,
`nick.conf` e o histórico de decisões (`HISTORY.md`).

Pressione `i` no projeto para ver e adotar o padrão curto de instruções dos agentes
(`AGENTS.md`). Para conferir as instruções fora da TUI, rode `nick instructions validate` na
pasta do projeto. Veja [Instruções do projeto](docs/instrucoes.md).

## Suíte antes do Review

O nick pode rodar os testes do projeto, sem IA, antes de abrir o Review, e entregar ao agente só
o resumo. Preencha **Suíte antes do Review** na configuração do projeto, com os comandos
separados por `;` (ex: `REVIEW_CHECKS="cargo test; npm run lint"`). Os comandos rodam sem shell e,
com a jail ligada, dentro dela. Se a raiz do projeto tem uma venv do Python (`.venv/` ou `venv/`),
eles rodam com ela, e o painel diz qual; para desligar, use `REVIEW_CHECKS_VENV_ENABLED="false"`.

Para cada comando que não passou, o resumo mostra os trechos com sinais de falha e o fim da saída.

Ao abrir um Review em sessão nova, escolha rodar a suíte e confirme a prévia. A suíte roda em
segundo plano, e você pode usar os outros agentes. Se tudo passar, o Review abre sozinho; se não,
o nó espera: `g` segue para o Review com o resultado, `b` devolve ao Dev e `x`
descarta. Se a suíte falhou por causa do ambiente, e não do código, `a` pede que o próprio agente
de Review a rode, sem citar a falha; "Abrir sem a suíte" faz o mesmo pedido. Para uma nova rodada, pressione `s` no agente de Review: o resultado é colado no
terminal dele, e você confere e envia com `Enter`. A saída completa fica em
`.nick/docs/<ID>/suite/`, e a da suíte rodada pelo agente, em `.nick/docs/<ID>/suite-agente/`.

## Devolver ao Desenvolvimento

Quando a suíte falha ou o Review reprova, pressione `b` no ticket, no agente de Review ou no nó da
suíte. Use `↑` e `↓` para escolher um dos Desenvolvimentos não arquivados do ticket ou abrir um
novo. Confira o motor, a data de abertura e o contexto. O diálogo mostra o que o escolhido ainda
não recebeu. Se ele estiver rodando, confira a mensagem colada e envie com `Enter`. Se estiver
parado, o nick retoma a conversa com a mensagem. Um agente aberto em outro nick não pode recebê-la
aqui. A devolução não muda a etapa do ticket.

O nick sugere quem recebeu a última devolução ou, na primeira vez, o último agente aberto. Se o
contexto desse agente ultrapassar o limite de **Contexto grande**, o nick sugere um novo. Use `0`
para desligar essa sugestão. Os demais agentes continuam no mesmo código. Se todos já receberam o
resultado, use `g` para abrir um Desenvolvimento sem devolução.

## Onde ficam seus dados

O nick guarda o banco SQLite (`nick.db`) com projetos, tickets e agentes e os logs dos
prompts (`logs/<projeto>-<id>/`) em `$XDG_STATE_HOME/nick/`. Quando `XDG_STATE_HOME` está
ausente, vazia ou contém um caminho relativo, usa `~/.local/state/nick/`. Esse estado é
compartilhado pelo binário instalado e pelo `cargo run` do mesmo usuário. Os arquivos da
pasta `.nick/` acompanham cada projeto.

## Atualização e desinstalação

No clone, use `git pull && make install` para atualizar ou `make uninstall` para remover o
nick. Repita o mesmo `PREFIX` se usou um prefixo personalizado. Se já apagou o checkout,
faça um novo clone e rode o comando nele.

A desinstalação remove os arquivos instalados pelo nick e preserva o banco, os logs,
os arquivos de cada projeto e os que você acrescentou ao diretório de instalação.

## Sandbox (ai-jail)

O ai-jail isola o agente no projeto e limita o acesso a arquivos, credenciais e rede.
Para ativá-lo, defina `JAIL_ENABLED="true"` na configuração do projeto. O nick verifica a
jail antes de abrir o agente e mostra o erro quando ela falha. Você pode ligar outros projetos
do nick para leitura dentro da jail. Consulte os requisitos, a configuração e os limites no
[guia do ai-jail](docs/ai-jail.md).

## Ajuda

Veja o [FAQ](FAQ.md) para problemas de instalação, terminal e sandbox.

## Testes do nick

Se você estiver trabalhando no código do Nick, rode `make dev-deps` na raiz do repositório
para instalar o **cargo-deny** na versão fixada em `install/dev_deps.txt`. Rode `make test`
para verificar a formatação, executar o Clippy e os testes Rust e conferir as licenças das
dependências.

## Licença

O nick é distribuído sob a GPL-3.0-only. Veja o texto integral em [LICENSE](LICENSE).

```
Copyright (C) 2026 Mozart Pinho
```

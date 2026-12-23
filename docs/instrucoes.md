# Instruções do projeto

Os agentes recebem as instruções do projeto em toda sessão. Quando esses arquivos crescem, cada
sessão começa mais cara e o Codex pode cortar o texto. O nick oferece um padrão curto, o mesmo
para o Claude e para o Codex:

| Conteúdo | Onde fica | Quando é lido |
| --- | --- | --- |
| Regras que valem sempre e um índice | `AGENTS.md`, na raiz | Em toda sessão, nos dois motores |
| Regras de um assunto | Um arquivo curto por assunto, em `docs/regras/` | Só quando a tarefa toca no assunto |
| Decisões antigas e motivos | `.nick/HISTORY.md`, versionado | Só em caso de dúvida, por trecho |

Se o projeto tiver um `CLAUDE.md`, ele contém só a linha `@AGENTS.md`. O padrão completo, com os
limites de tamanho e o guia de migração, é gravado no projeto como
`docs/regras/instrucoes.md`.

## O diálogo "Instruções do projeto"

Selecione o projeto na árvore e pressione `i`. O diálogo também abre logo depois de criar a
configuração de um projeto novo. Ele mostra:

- se o projeto segue o padrão (**Padrão em dia**) ou o que falta (**Migração pendente**);
- uma linha por arquivo, marcada com `✓` (segue o padrão), `✗` (falha na conferência) ou `–`
  (falta, mas não é obrigatório), com o tamanho e o limite;
- a última limpeza registrada e o ticket de migração aberto, se houver.

Os botões aparecem só quando fazem sentido. `Esc` fecha o diálogo sem gravar nada.

- **Criar o que falta** cria os arquivos do esqueleto que ainda não existem e acrescenta a linha
  `!HISTORY.md` ao `.nick/.gitignore`, para o histórico ser versionado. Antes de gravar, o nick
  lista exatamente o que vai criar e pede confirmação. Ele nunca sobrescreve um arquivo. Um
  `CLAUDE.md` com regras próprias fica intacto, e nesse caso o `AGENTS.md` não é criado: o
  Codex lê o `CLAUDE.md` só quando não há `AGENTS.md`, e um esqueleto esconderia as regras dele.
  Quem cria o `AGENTS.md` é o ticket de migração. O nick não grava através de links: se o
  arquivo, ou uma pasta do caminho dele, for um link, ele avisa e não cria nada por ali. A linha
  `!HISTORY.md` é exigida mesmo que nada ignore o histórico. Com ela presente, o nick pergunta ao
  git se o histórico continua ignorado (por exemplo, por um `*` depois da linha ou por um `.nick/`
  no `.gitignore` da raiz). Se continuar, o diálogo mostra a regra culpada e o ajuste é à mão. Se o
  git falhar, a conferência também falha.
- **Criar ticket de migração** cria, com confirmação, um ticket comum do projeto, com o título
  "Migrar as instruções do projeto para o padrão AGENTS.md". Ele segue o fluxo Tech Leader →
  Dev → Review como qualquer ticket. Ao abrir o Tech Leader dele (`g`), o formulário já vem com
  o título e com uma descrição pronta: o que é a migração, o guia a seguir, a lista
  `regras-revisao.md`, a sua aprovação antes de apagar o texto antigo, a sentinela e os limites.
  Você pode editar o texto antes de enviar. O Dev e o Review recebem essas regras pelo plano.
  Cada projeto tem no máximo um ticket de migração aberto,
  mesmo com dois nicks abertos ao mesmo tempo. Com um aberto, o diálogo mostra o ID dele em vez
  do botão.

Se forem muitos avisos para a altura do terminal, o diálogo corta as linhas que não cabem e diz
quantas são; os botões continuam visíveis.

## Como o ticket de migração é contado

O ticket de migração nasce marcado, e o nick mede os arquivos lidos em toda sessão nesse momento
(o "antes"). Quando você move o ticket para **Concluído**, o nick confere as instruções do
projeto naquele momento:

- se a conferência passa, a limpeza é registrada com a data e o "depois", e a barra de status
  mostra o tamanho de antes e de depois;
- se falha, o ticket vai para Concluído mesmo assim, nada é registrado e a barra diz o motivo.

Rejeitar ou apagar o ticket não registra nada. Tirar o ticket de Concluído anula o registro. Um
ticket concluído com a branch ainda sem merge lê os arquivos antigos: a conferência falha, e
nada é registrado.

O ticket gasta tokens e pode remover regras, por isso só você o cria. No ticket, a IA lista cada
regra do texto antigo em `.nick/docs/<ID>/regras-revisao.md`, como mantida, movida, que virou
histórico ou removida. Aprove essa lista antes de o texto antigo ser apagado.

## Arquivos globais

`~/.claude/CLAUDE.md` e `~/.codex/AGENTS.md` seguem as mesmas regras, mas o nick nunca os
altera. Eles só mudam com a sua autorização explícita, num pedido separado.

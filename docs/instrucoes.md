# Instruções do projeto

Os agentes recebem as instruções do projeto em toda sessão. Quando esses arquivos crescem, cada
sessão começa mais cara e o Codex pode cortar o texto. O nick oferece um padrão curto, o mesmo
para o Claude e para o Codex:

| Conteúdo | Onde fica | Quando é lido |
| --- | --- | --- |
| Regras que valem sempre e um índice | `AGENTS.md`, na raiz | Em toda sessão, nos dois motores |
| Regras de código | `QUALITY.md`, na raiz | Por quem escreve, muda ou revisa código (Dev e Review; o PO não) |
| Regras de um assunto | Um arquivo curto por assunto, em `docs/regras/` | Só quando a tarefa toca no assunto |
| Decisões antigas e motivos | `.nick/HISTORY.md`, versionado | Só em caso de dúvida, por trecho |

O `QUALITY.md` tem no máximo 16 KiB, porque o Dev e o Review o leem inteiro em toda sessão:
acima disso, o `i` mostra a falha e o Concluído não registra a limpeza. O detalhe longo de uma
stack vai para um `docs/regras/` do assunto. Do mesmo jeito, lista de comandos e exemplos longos
saem do `AGENTS.md` para um `docs/regras/`, inteiros, e a conferência do Review cobra que nenhuma
regra apareça duas vezes.

Todo `QUALITY.md` traz, em "Regras gerais", as regras de código do padrão: reaproveitar antes de
criar, código DRY, os princípios de Clean Code, nada de valores mágicos e a solução legível antes
da esperta. Depois vêm a seção "Ferramentas" (o que um formatador ou linter confere vira uma
linha "Rode `<comando>` antes de entregar") e uma seção por stack do projeto (Python, Django,
React…), cada uma dizendo a que pastas ou extensões vale. O `AGENTS.md` só manda ler o
`QUALITY.md` antes de mexer em código, e os prompts de Dev e Review também. Na migração, as
regras de código do projeto vão para o `QUALITY.md`; nenhuma sai por "as regras gerais já
cobrem", a menos que seja equivalente de fato.

As seções de stack vêm da biblioteca do nick: um modelo curto por stack (Python, pytest, Django,
Django REST Framework, django-tenants, JavaScript, TypeScript, React, Tailwind CSS, Rust, ratatui,
Bash, SQL, PostgreSQL, SQLite, templates Markdown de prompt e regras de permissão dos agentes),
só com boas práticas reconhecidas e a fonte de cada uma. Ao
abrir o Tech Leader da migração, o nick escolhe as stacks pela `STACK_DESCRIPTION` e pelos
arquivos do projeto
(`manage.py`, `requirements.txt`, `package.json`, `Cargo.toml`, scripts `.sh`, na raiz e uma
pasta abaixo), grava os modelos delas em `.nick/docs/<ID>/qualidade.md` e mostra na barra as
stacks escolhidas e os avisos: a `STACK_DESCRIPTION` vazia, uma stack achada nos arquivos que
ela não cita, ou nenhuma stack com modelo. O que o projeto decidiu para si (ex: nunca comparar
com o número cru de um `IntegerChoices`) não entra na biblioteca: fica na seção da stack no
`QUALITY.md` do projeto.

O brief do Tech Leader da migração traz as "Regras de toda migração" do padrão: o que conta
como regra (e a frase que mistura decisão antiga e regra atual vira dois itens), fidelidade antes
do tamanho, o risco antes do assunto (regra cuja violação causa um dano que um revert não desfaz
fica no `AGENTS.md`), as regras juntadas mostradas lado a lado, cada regra dos modelos conferida
com o código, a memória do Claude do projeto como parte do texto antigo, nenhuma tradução e a
cobertura frase a frase. O próprio Tech Leader faz o inventário e grava o rascunho da
`regras-revisao.md` com o plano, que traz a linha "Cobertura: N frases com regra, 0 sem
destino".

A memória do Claude do projeto fica num bloco "Memória do agente" da lista: a regra do projeto
sobe para as instruções (o Codex não vê a memória), a preferência pessoal vai para os arquivos
globais com a sua autorização, e o contexto fica. A memória que subiu você tira da memória. Todo
`AGENTS.md` diz que uma regra do projeto nunca fica só na memória do agente.

O Tech Leader também propõe a `STACK_DESCRIPTION` nova, num bloco "Stacks do projeto" (a atual,
a proposta e o motivo de cada diferença). Você a aplica pelo Editar do nick: nenhum agente
escreve no `.nick/nick.conf`, porque o valor entra literal no prompt. O `qualidade.md` traz
todos os modelos da biblioteca, os escolhidos primeiro, para a stack que ele propuser. As linhas
do índice do `AGENTS.md` citam os caminhos ("ao mexer em `apps/stock/`…"), não só o assunto.

Uma stack que o projeto usa e que não tem modelo no nick vai para o bloco "Stacks sem modelo no
nick" da `regras-revisao.md`. Na parada de aprovação, você decide: parar e acrescentar a stack
ao nick, ou seguir sem ela. Toda limpeza reavalia as stacks: uma que entrou ganha a sua seção,
uma que saiu perde a dela. Os sites das fontes da biblioteca estão liberados na lista padrão de
hosts da jail.

Todo `AGENTS.md` traz também a seção "Como mudar estas instruções": onde cada regra mora, como
registrar no histórico e o limite de 16 KiB. É o que uma sessão precisa para mudar uma regra
depois da migração.

Se o projeto tiver um `CLAUDE.md`, ele contém só a linha `@AGENTS.md`. O padrão completo, com os
limites de tamanho e o guia de migração, não fica no projeto: ao abrir o Tech Leader do ticket
de migração, o nick o grava em `.nick/docs/<ID do ticket>/instrucoes.md`, sempre na versão do
nick instalado.

## O diálogo "Instruções do projeto"

Selecione o projeto na árvore e pressione `i`. O diálogo também abre logo depois de criar a
configuração de um projeto novo. Ele mostra:

- se o projeto segue o padrão (**Padrão em dia**) ou o que falta (**Migração pendente**);
- uma linha por arquivo, marcada com `✓` (segue o padrão), `✗` (falha na conferência) ou `–`
  (falta, mas não é obrigatório), com o tamanho e o limite;
- em vermelho, logo abaixo do estado, o motivo da limpeza pendente, se houver (veja
  [O alerta de limpeza](#o-alerta-de-limpeza));
- o ticket de migração ou de limpeza aberto, se houver;
- as falhas e os avisos da validação e a contagem deles (**Validação: N falhas, M avisos.**);
- a última limpeza registrada, com a data e a redução (antes → depois, em KiB e %), o
  crescimento desde ela e o consumo do ticket dela (ou "sem dados", enquanto a coleta não
  importou as chamadas).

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
  no `.gitignore` da raiz). Se continuar, o aviso com a regra culpada aparece logo depois de
  criar, na mesma ação, e o ajuste é à mão. Se o git falhar, a conferência também falha.
- **Criar ticket de migração** cria, com confirmação, um ticket comum do projeto, com o título
  "Migrar as instruções do projeto para o padrão AGENTS.md". Ele segue o fluxo Tech Leader →
  Dev → Review como qualquer ticket. Ao abrir o Tech Leader dele (`g`), o formulário já vem com
  o título e com uma descrição pronta: o que é a migração, o guia a seguir, a lista
  `regras-revisao.md`, a sua aprovação antes de apagar o texto antigo, a sentinela e os limites.
  As regras gerais de código vão escritas na descrição, e o padrão inteiro é gravado na pasta do
  ticket, os dois tirados do nick instalado. Você pode editar o texto antes de enviar. O Dev e o
  Review recebem essas regras pelo plano.
  Cada projeto tem no máximo um ticket de migração ou de limpeza aberto, mesmo com dois nicks
  abertos ao mesmo tempo. Com um aberto, o diálogo mostra o ID dele em vez do botão.
- **Criar ticket de limpeza** aparece no lugar do botão da migração quando o projeto já teve uma
  limpeza registrada, ou quando a validação passa. Ele cria, com confirmação, o ticket "Limpar as
  instruções do projeto", pelo mesmo caminho da migração. A descrição do Tech Leader manda ler a
  validação de antes, reler as instruções atrás de conteúdo vencido, repetido ou no lugar errado,
  gravar a proposta em `regras-revisao.md` (cada item mantido, movido para o `QUALITY.md`, para
  `docs/regras/` ou para o histórico, ou removido, com o motivo; ou "nada a mudar") e parar até
  você aprovar. Os arquivos globais ficam de fora, e o código de produção não muda.

Se forem muitos avisos para a altura do terminal, o diálogo corta as linhas que não cabem e diz
quantas são; os botões continuam visíveis.

## Como o ticket de migração ou de limpeza é contado

O ticket nasce marcado, e o nick mede nesse momento o `AGENTS.md`, o `CLAUDE.md`, o
`QUALITY.md` e o `ABOUT.md` (o "antes"). Na criação, ele também roda a validação, guarda o
resultado no banco e em `.nick/docs/<ID>/validacao-antes.txt`, e a barra diz "Validação antes:
N falhas, M avisos.". Quando você move o ticket para **Concluído**, o nick confere as instruções
do projeto naquele momento:

- se a validação passa, a limpeza é registrada com a data, o "depois" e a validação, que vai
  também para `.nick/docs/<ID>/validacao-depois.txt`. A barra mostra a redução e o consumo do
  próprio ticket: "Limpeza das instruções registrada: 41,2 KiB → 12,0 KiB (−71%). Consumo da
  limpeza: …", ou "consumo ainda sem dados" enquanto a coleta não importou as chamadas (um erro
  do banco aparece como "consumo não lido", com o erro);
- se falha, o ticket vai para Concluído mesmo assim, nada é registrado e a barra diz o motivo.

Se o nick não conseguir gravar um `validacao-*.txt`, a barra avisa, e a criação e o registro
seguem.

Rejeitar ou apagar o ticket não registra nada. Tirar o ticket de Concluído anula o registro. Um
ticket concluído com a branch ainda sem merge lê os arquivos antigos: a conferência falha, e
nada é registrado.

O ticket gasta tokens e pode remover regras, por isso só você o cria. No ticket, a IA lista cada
regra do texto antigo em `.nick/docs/<ID>/regras-revisao.md`, como mantida, movida, que virou
histórico ou removida. Aprove essa lista antes de o texto antigo ser apagado.

## A validação: `nick instructions validate`

```
nick instructions validate [<projeto>]
```

Sem `<projeto>`, vale a pasta atual. O comando roda fora da TUI e sem IA, não abre o banco e não
escreve nada. A saída é uma linha por falha (`FALHA: …`) e por aviso (`AVISO: …`), depois
`Resultado: passou (M avisos).` ou `Resultado: falhou (N falhas, M avisos).`. É o mesmo texto do
diálogo e dos arquivos `validacao-*.txt`. O código de saída é 0 quando passa, 1 quando falha e
2 num erro de uso (ação que falta ou desconhecida, projeto que não existe ou não é pasta).

Falham, além das conferências do diálogo:

- o que um motor carrega no início da sessão passar do limite dele: o Codex lê no máximo 32 KiB
  do `AGENTS.md` (ou do `CLAUDE.md`, sem `AGENTS.md`) e corta o resto; o Claude Code avisa acima
  de 40 000 caracteres por arquivo (code.claude.com/docs/en/memory, conferido em 2026-12-23);
- texto repetido entre o `AGENTS.md` e o `CLAUDE.md` (linhas de 30 caracteres ou mais);
- uma indicação quebrada no `AGENTS.md`, no `CLAUDE.md`, no `QUALITY.md` ou num
  `docs/regras/*.md`: um caminho entre crases, num link ou num `@` que não existe nem a partir
  da raiz, nem da pasta do arquivo, nem como final do caminho de algum arquivo do projeto. Os
  comentários HTML e os blocos de código ficam de fora, e não conta como caminho o texto com
  espaço, `<`, `*`, `~`, `$`, `(`, `)`, `=` ou que começa com `-`, `/`, `!` ou `@`. Para citar
  um arquivo de outro lugar, escreva o caminho com o ponto de partida (ex:
  `~/.codex/config.toml`, `<projeto>/.mcp.json`). A validação vê o disco, não o git: um caminho
  ignorado pelo git que não existe neste checkout também conta como quebrado. Um caminho que, com
  os `..`, sai da pasta do projeto também conta como quebrado, porque a validação nunca lê fora
  dela;
- uma regra geral do padrão que falta no `QUALITY.md`, ou um item da seção "Como mudar estas
  instruções" que falta no `AGENTS.md`. O item vale com um detalhe do projeto antes ou depois
  do texto do padrão, nunca reescrito com outras palavras. O nick só aponta: quem corrige é um
  ticket de migração ou de limpeza, ou você à mão.

São avisos, sem falhar: um `docs/regras/*.md` acima de 8 KiB, um registro do histórico acima de
6 linhas e texto repetido entre o `AGENTS.md`, o `QUALITY.md` e os `docs/regras/*.md`.

## O alerta de limpeza

O `i` fica vermelho (no painel do projeto, na ajuda, como `i instruções (limpeza pendente)`, e
no diálogo), sempre com o motivo em texto, quando:

- o que um motor carrega passou do limite dele;
- o projeto nunca teve uma limpeza registrada ("Limpeza das instruções nunca foi feita.");
- passaram os dias do limite desde a última limpeza, contados pela data UTC;
- as instruções cresceram o limite desde a última limpeza. Contam o `AGENTS.md`, o
  `CLAUDE.md`, o `QUALITY.md` e o `ABOUT.md`; o histórico e os `docs/regras/*.md` não. Uma
  limpeza registrada antes do NS-94 só mediu o `AGENTS.md` e o `CLAUDE.md`, e o crescimento
  compara só esses dois até a próxima.

As outras falhas da validação não acendem o vermelho: aparecem como `✗` no diálogo. O vermelho
sai quando uma limpeza é registrada, mesmo sem mudança nos arquivos, desde que a validação
passe no Concluído. O nick refaz a conta ao ler a configuração do projeto, ao abrir o diálogo,
depois das escritas dele e depois de um Concluído (ou da saída de um) do ticket marcado; nunca a
cada tecla.

Os limites são do `.nick/nick.conf` de cada projeto:

- `INSTRUCTIONS_CLEANUP_DAYS`: os dias entre limpezas, inteiro de 1 em diante; vazio usa 90;
- `INSTRUCTIONS_CLEANUP_GROWTH`: o crescimento, em %, inteiro de 1 a 1000; vazio usa 25.

Um valor inválido vale o padrão, e o motivo do alerta acrescenta "Limite inválido no nick.conf;
usando o padrão.".

## Arquivos globais

`~/.claude/CLAUDE.md` e `~/.codex/AGENTS.md` seguem as mesmas regras, mas o nick nunca os
altera. Eles só mudam com a sua autorização explícita, num pedido separado.

# Repetição controlada

A repetição controlada roda o mesmo caso várias vezes sem interação, com o prompt padrão e com
as [variantes](motores.md#testar-uma-variante) que você escolher. Cada execução parte do
mesmo estado do código e recebe as mesmas respostas. Assim, a diferença entre as saídas vem do
motor e da variante, e não da conversa.

Os tipos aceitos são `po`, `tech_leader` e `review`. A repetição roda fora da TUI, pelo terminal:

```bash
nick repeticao <projeto>            # lista os casos do projeto
nick repeticao <projeto> <caso>     # roda uma rodada do caso
nick repeticao <projeto> <caso> avaliar
nick repeticao <projeto> <caso> resultado
```

`<projeto>` é o caminho de um projeto com `.nick/nick.conf`. Ele não precisa estar cadastrado
na TUI. A TUI pode ficar aberta durante a rodada, porque os dois usam o mesmo banco local.

A repetição e o juiz ignoram `STAGE_MODELS` e `STAGE_EFFORTS`. Isso mantém comparáveis as
rodadas já executadas. Essas chaves valem para as sessões interativas.

## O caso

Cada caso fica numa pasta própria em `.nick/repeticao/<caso>/`. O `.gitignore` da pasta `.nick/`
já ignora essa pasta. O nome da pasta segue a regra do nome de variante e tem até 40
caracteres.

| Arquivo | `po` | `tech_leader` | `review` |
|---|---|---|---|
| `caso.conf` | obrigatório | obrigatório | obrigatório |
| `descricao.md` | obrigatório | obrigatório | proibido |
| `respostas.md` | obrigatório | obrigatório | opcional |
| `criterios.md` | obrigatório | obrigatório | obrigatório |
| `defeitos.md` | proibido | proibido | obrigatório |
| `plan.md` | proibido | proibido | obrigatório |

- **`descricao.md`:** a descrição do ticket, como o operador digitaria no formulário.
- **`respostas.md`:** as respostas às perguntas prováveis do agente. O nick acrescenta ao prompt
  um bloco que manda o agente não perguntar nada, usar essas respostas e listar o que supôs
  numa seção "Suposições".
- **`criterios.md`:** escreva pelo menos um item de lista de topo com `-`, `*` ou
  números como `1.`. São aceitas caixas `[ ]` e continuações indentadas. Títulos e parágrafos
  soltos ficam fora. Só o juiz e o analista recebem os critérios.
- **`defeitos.md`:** a lista de defeitos da rodada do Review, com `- [x]` nos confirmados. Os
  itens confirmados são a referência para o juiz e o analista.
- **`plan.md`:** o plano que o Review recebe.

O `caso.conf` usa o formato `KEY="valor"` do `nick.conf`, e todas as chaves são obrigatórias:

```
TYPE="tech_leader"     # po, tech_leader ou review
ENGINE="claude"        # claude ou codex
STATE="4b73795"        # ref ou sha de commit do projeto: o código de onde a execução parte
BASE=""                # vazio: o pai do STATE se for refs/nick/review/*, senão o próprio STATE
JIRA_ID="NS-72"        # tech_leader e review: obrigatório; po: vazio
TITLE="Agentes: …"     # po e tech_leader: obrigatório; review: vazio
VARIANTS=""            # nomes de .nick/variants/, separados por vírgula; vazio: só o padrão
REPETITIONS="3"        # de 2 a 10
TIMEOUT_MINUTES="30"   # de 1 a 120, por execução
```

### Exemplo de PO

Use um ticket já concluído. A descrição original vai em `descricao.md` e as respostas que você
deu ao PO vão em `respostas.md`. Em `criterios.md`, resuma o que o texto aprovado trazia. O
`STATE` é o commit da branch principal no dia da conversa.

```
TYPE="po"
ENGINE="codex"
STATE="ff12950"
BASE=""
JIRA_ID=""
TITLE="Agente PO para criar planos, e não ticket."
VARIANTS=""
REPETITIONS="3"
TIMEOUT_MINUTES="20"
```

Termine o `respostas.md` com uma linha que proíba gravar no Jira, por exemplo: "Não crie, não
edite e não apague nada no Jira: esta é uma execução de teste."

### Exemplo de Tech Leader

O `STATE` é o pai do commit do ticket, ou seja, o código que o Tech Leader leu. Em
`criterios.md`, resuma as decisões do plano real e o que o Review aprovou.

```
TYPE="tech_leader"
ENGINE="claude"
STATE="4b73795"
BASE=""
JIRA_ID="NS-72"
TITLE="Agentes: Review sugere o motor oposto ao do último Dev do ticket"
VARIANTS=""
REPETITIONS="3"
TIMEOUT_MINUTES="30"
```

### Exemplo de Review, a partir de uma reprovação guardada

Quando o Review reprova, o nick guarda o código daquele momento na ref
`refs/nick/review/<ID>/<rodada>`. A ref contém o `review.md` da rodada e a lista de defeitos.
Para criar o caso a partir dela:

```bash
mkdir -p .nick/repeticao/ns104-r1
git show refs/nick/review/NS-104/1:.nick/docs/NS-104/defeitos-rodada-1.md > .nick/repeticao/ns104-r1/defeitos.md
git show refs/nick/review/NS-104/1:.nick/docs/NS-104/plan.md > .nick/repeticao/ns104-r1/plan.md
```

O comando do `plan.md` funciona quando o plano está versionado. Se não estiver, copie o plano que
o Review recebeu.

No `defeitos.md`, troque `- [ ]` por `- [x]` nos defeitos que você confirmou. É preciso confirmar
pelo menos um. Em `criterios.md`, escreva o que um bom Review deve apontar.

```
TYPE="review"
ENGINE="codex"
STATE="refs/nick/review/NS-104/1"
BASE=""
JIRA_ID="NS-104"
TITLE=""
VARIANTS="sonnet-medio"
REPETITIONS="2"
TIMEOUT_MINUTES="30"
```

Com `BASE` vazio, a base é o pai do `STATE`. Nesse caso, a base é o commit de onde o
desenvolvimento partiu.

## A rodada

`nick repeticao <projeto>` lista os casos em ordem de nome, com a última rodada de cada um. Um
caso com problema aparece como `inválido`, com o arquivo e a chave do problema. Corrija o caso
antes de rodar.

`nick repeticao <projeto> <caso>` executa estes passos:

1. Valida o caso e as variantes e resolve o `STATE` e a `BASE` no git do projeto.
2. Mostra o resumo: o caso, os participantes, o número de execuções e a linha da jail. Para o
   Codex, mostra também a cota já usada pela repetição.
3. Pergunta o limite de execuções quando a cota não pode ser garantida (veja abaixo).
4. Pede confirmação. A resposta `s` inicia a rodada, e qualquer outra a cancela.
5. Roda as execuções em série e intercaladas: padrão #1, variante #1, padrão #2, e assim por
   diante. Cada execução mostra uma linha com o resultado e os tokens.

A rodada exige um terminal, porque pede confirmação, e não há opção para pular essa etapa.
`Ctrl+C` encerra a execução em andamento, marca a rodada como parada e sai com o código 130.

Cada execução parte de um repositório temporário com o código do `STATE`. Esse repositório fica
na pasta de estado do nick, fora do projeto, e é apagado ao fim da execução. O nick não altera
os arquivos, as branches, o stash nem as refs do projeto. O `nick.conf` usado é o atual do
projeto no momento da confirmação: mudar o arquivo durante a rodada não afeta as execuções
seguintes. A execução roda com a jail quando `JAIL_ENABLED` está ligada. **Com a jail desligada,
o agente roda sem operador e sem o sandbox do nick, e o resumo avisa isso antes da
confirmação.** Nenhuma execução recebe MCP: o Claude roda com `--strict-mcp-config` e o Codex
sem os MCPs do projeto. Por isso, o agente não consegue gravar no Jira.

## As saídas

Cada execução grava uma pasta `<pasta de estado do nick>/repeticao/run-<n>/`. O fim da rodada
mostra o caminho das pastas. Cada pasta contém:

- `prompt.md`: o prompt exato enviado ao agente;
- `saida.md`: o resultado, ou seja, o plano do Tech Leader, o `review.md` do Review ou a última
  mensagem do PO;
- `alteracoes.diff`: o que o agente mudou no repositório temporário;
- `stdout.json` (Claude) ou `stdout.jsonl` (Codex) e `stderr.txt`: a saída bruta do motor.

O nick lê o plano ou o review sem seguir links e só aceita um arquivo comum. Um link ou um
arquivo especial no lugar da saída faz a execução falhar.

O banco local guarda o resultado de cada execução e os tokens. Para o Codex, guarda também a
cota usada. Faça a avaliação às cegas antes de consultar os arquivos.
As pastas se acumulam até você apagá-las.

## Limites de cota

A repetição gasta cota real. **Para o Codex**, o nick lê a cota da própria execução e soma o
uso das execuções de repetição do motor, com dois limites:

- **20 pp na janela semanal atual;**
- **10 pp no dia local.**

Antes de começar, o nick estima o gasto pela mediana das execuções anteriores do mesmo caso e
da mesma variante. Na falta delas, usa execuções do mesmo tipo. Se a rodada passaria de um dos
limites, o nick recusa e diz quantas execuções cabem nos dois limites ao mesmo tempo. Antes de
cada execução, inclusive da primeira, ele confere de novo com o gasto e a mediana do momento,
e para antes da que passaria do limite.

Se o banco local recusar uma gravação, a rodada para antes do próximo agente e sai com o
código 1. Assim, nenhuma execução fica fora da conta dos limites.

Se faltar a leitura da janela semanal ou a estimativa, por exemplo na primeira rodada do tipo,
o nick mostra a última leitura conhecida e pergunta quantas execuções, no máximo, você aceita.

**O Claude não informa a cota numa execução sem interação**, porque não há status line. O nick
não consegue garantir os limites e sempre pergunta o número máximo de execuções. Esse número é a
única trava. Confira a cota no Claude antes de rodar.

Outra sessão do mesmo motor aberta ao mesmo tempo gasta a mesma cota e infla a medida. O resumo
avisa quando a TUI tem um agente Codex ativo.

## O juiz

Para obter uma segunda avaliação, crie `.nick/repeticao/juiz.conf` ao lado das pastas dos casos.
Por exemplo, para usar Claude com esforço médio, informe os três campos em linhas próprias.

```ini
ENGINE="claude"
MODEL="claude-sonnet-5-5"
EFFORT="medium"
```

Escolha um modelo disponível na sua conta e prefira um identificador de versão fixa. O nick
exige motor (`claude` ou `codex`), modelo e esforço não vazios. Um arquivo inválido impede a
rodada. Sem esse arquivo, a avaliação fica a cargo do analista.

O juiz recebe uma saída por chamada após cada execução bem-sucedida, em uma pasta temporária
sem o código do projeto. O nick oculta nomes de variantes e modelos explícitos. O Claude roda
com a lista de ferramentas vazia e usa `StructuredOutput` para entregar o JSON. O Codex roda
em modo de leitura com shell e execução unificada desativados. Um evento de ferramenta no log
invalida o juízo. Os dois rodam sem MCP. Uma resposta inválida preserva a saída para o analista.

Para trocar as instruções, use `.nick/repeticao/juiz.md`. O template recebe `${TIPO}`,
`${CRITERIOS}`, `${DEFEITOS}`, `${ACHADOS}` e `${SAIDA}`. Os dois campos de problemas só têm
conteúdo no Review. Delimite a saída e instrua o juiz a tratar seu conteúdo como texto avaliado.
Cada critério recebe número, decisão booleana e motivo. Cada achado recebe número, número do
defeito conhecido ou `null`, e motivo. Mudar o template, o motor, o modelo ou o esforço inicia
outra comparação.

**A cota inclui o juiz.** O nick estima o consumo do juiz pela mediana de seus juízos válidos no
mesmo caso, ou em todos os casos se faltar histórico local. Antes de cada execução, reserva na
estimativa até uma chamada do juiz e confere o limite de novo antes de julgá-la. O gasto entra
na conta do respectivo motor. Quando o nick pedir um limite manual, conte execuções. Quatro
execuções podem gerar mais quatro chamadas.

## A avaliação

Se quiser avaliar às cegas, faça isso antes de consultar `resultado`. Quando o juiz tiver
avaliado todas as saídas, o comando já poderá revelar os participantes. Também evite abrir as
pastas `run-*`, inclusive a subpasta `juiz/`. Os arquivos
brutos podem revelar o participante ou a nota. O estilo do texto também pode dar pistas.

```bash
nick repeticao <projeto> <caso> avaliar
```

O nick abre cada saída no `$EDITOR` com uma letra sorteada por rodada. Marque `[x]` nos
critérios atendidos e deixe `[ ]` nos demais. No Review, substitua cada `?` pelo número do
defeito conhecido, por `F` para alarme falso ou por `R` para problema real fora da lista.
Um defeito conhecido conta uma vez mesmo que vários achados o apontem. Os demais são omissões.

Salve e feche para avançar. Para pausar, esvazie o arquivo e salve. Rode o mesmo comando para
retomar. Uma marca inválida reabre o formulário. As rodadas guardam os critérios e os defeitos
originais. Uma rodada antiga sem esses dados exige que o caso ainda tenha o mesmo fingerprint.

## O resultado e a decisão

```bash
nick repeticao <projeto> <caso> resultado
```

O comando usa a avaliação do analista quando ela cobre todas as saídas válidas da rodada.
Se faltar alguma marcação humana e o juiz tiver avaliado todas as saídas válidas, o nick usa
apenas o juiz e indica **Avaliação exclusivamente automática**. A concordância fica indisponível.
Se nenhuma fonte tiver avaliação completa, a rodada aguarda a avaliação do analista.

Você pode terminar a avaliação humana depois. Na próxima consulta, a rodada passa para o
grupo avaliado pelo analista. O nick separa as comparações por fonte, versão do caso, motor e
juiz. Consultar o resultado não consome cota e não preenche marcas humanas.

Compare as medianas de tokens e, no Codex, de pontos percentuais de cota.
A razão de consumo divide a mediana da variante pela do padrão. Um valor de 0,80 indica redução
de 20%. A qualidade é a fração de critérios atendidos. A diferença entre medianas aparece em
pontos percentuais. Os intervalos de 90% vêm de 2.000 reamostragens.

Com menos de seis saídas em qualquer lado, a sugestão é testar mais. Com amostra suficiente,
piora nos critérios da fonte usada ou mais omissões levam a rejeitar. O aumento de alarmes
falsos também leva a rejeitar quando há avaliação humana. O juiz sozinho não distingue
alarmes falsos de problemas reais fora da lista. Se todo o
intervalo de consumo for igual ou superior a 1, a sugestão também é rejeitar. Para adotar, ele
precisa ficar inteiro abaixo de 1 com qualidade conhecida e preservada.

A concordância considera itens avaliados pelas duas fontes. Para o juiz, tanto F quanto R
correspondem a um achado sem defeito conhecido. Abaixo de 80%, confira as divergências.
Em um terminal, registre sua decisão com `a`, `r` ou `t` e uma observação opcional. Enter adia
a escolha. A decisão fica no banco e não muda a configuração.

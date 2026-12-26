# Padrão das instruções do projeto

Vale para qualquer arquivo de instruções lido pelo Claude ou pelo Codex. Siga-o ao criar,
mudar, mover ou remover uma regra. Ele não fica no projeto: o nick o grava na pasta do ticket
de migração (`.nick/docs/<ID>/instrucoes.md`), e o que vale depois da migração vai no próprio
`AGENTS.md`, na seção "Como mudar estas instruções".

## O que entra em cada lugar

- `AGENTS.md` (raiz): só as regras que valem em **toda** tarefa (idioma, commit, permissões,
  testes, e a de ler o `QUALITY.md` antes de mexer em código) e toda regra cuja violação
  causa um dano que um revert não desfaz, mesmo que seja de um assunto; a seção "Como mudar
  estas instruções" e um **índice** de `docs/regras/*.md`, uma linha por arquivo que
  cita os caminhos ("ao mexer em `apps/stock/` ou em `apps/orders/services/`, leia
  `docs/regras/estoque.md`"), com o assunto só quando não há caminho ("ao escrever um teste").
  Sem histórico, sem "por quê" longo, sem exemplos longos nem lista de comandos (vão para um
  `docs/regras/`).
- `QUALITY.md` (raiz): as regras de código, lido por quem escreve, muda ou revisa código (o
  PO não o recebe): as regras gerais abaixo, a seção "Ferramentas" (o que um formatador ou
  linter confere vira uma linha "Rode `<comando>` antes de entregar") e uma seção por stack
  (Python, Django, React…), cada uma começando por "Vale para: <pastas ou extensões>". Uma
  regra de código do projeto nunca sai por "as regras gerais já cobrem", a menos que seja
  equivalente de fato.
- `docs/regras/<assunto>.md`: as regras de um assunto, curtas e no imperativo. Um assunto por
  arquivo; o nome do arquivo é o assunto. É lido só quando a tarefa toca no assunto.
- `.nick/HISTORY.md` (versionado): um registro por decisão antiga, no formato abaixo. Não é
  regra vigente.
- `CLAUDE.md`: se existir, contém **só** a linha `@AGENTS.md`. Motivo: o Claude Code lê o
  `AGENTS.md` sozinho só quando não há `CLAUDE.md` (e só a partir da versão 2.1.277);
  versões antigas precisam do import; um `CLAUDE.md` com regras próprias faz cada motor
  seguir regras diferentes.
- `ABOUT.md` (ou equivalente): não guarda regras; é removido ou vira uma apresentação curta.

## Regras gerais que todo QUALITY.md traz

Estas linhas ficam na seção "Regras gerais" de todo `QUALITY.md`, iguais. O projeto
pode acrescentar regras suas; remover uma destas pede um registro no histórico com o motivo.

- Antes de criar algo novo, procure o que já existe no projeto (código, dependências,
  convenções) e prefira reaproveitar ou estender; o código novo é escrito do jeito do código
  parecido que já existe.
- Mantenha o código DRY: cada regra ou conhecimento mora num lugar só. Antes de copiar um
  trecho, extraia o que é comum (função, constante, bloco), desde que o reuso seja real.
- Siga os princípios de Clean Code: nomes que dizem o que a coisa é; funções pequenas, com uma
  responsabilidade; sem código morto nem comentário que só repete o código; erros tratados de
  forma explícita, nunca engolidos.
- Sem valores mágicos: números e textos com significado (códigos, estados, permissões) viram
  uma constante ou um nome que diz a intenção.
- Entre uma solução esperta e uma legível, escolha a legível: explícito é melhor que
  implícito.

## Seção "Como mudar estas instruções" que todo AGENTS.md traz

Fica em todo `AGENTS.md`, igual, depois de "Regras que valem sempre":

- Regra que vale em toda tarefa, ou cuja violação causa um dano que um revert não desfaz, fica
  neste arquivo; regra de código fica no `QUALITY.md`; regra de um assunto fica em
  `docs/regras/<assunto>.md` (no máximo 8 KiB), com uma linha no índice abaixo. Cada regra
  mora num lugar só: ao mover uma, apague a origem.
- Uma regra do projeto vai para estas instruções, nunca só para a memória do agente: o outro
  motor não a vê.
- Uma regra que mudou é substituída no lugar. A decisão antiga, ou a regra que deixou de
  valer, vira um registro em `.nick/HISTORY.md`, no formato do cabeçalho dele; registre só o
  que explica uma regra de hoje ou evita repetir um erro.
- Este arquivo e o `CLAUDE.md` (só a linha `@AGENTS.md`) somam no máximo 16 KiB.

## Limites de tamanho

- Carregado em toda sessão (`AGENTS.md` + `CLAUDE.md` da raiz): no máximo **16 KiB (16 384
  bytes)**, a metade do menor limite de leitura dos dois motores. O Codex lê no máximo 32 KiB
  das instruções do projeto (`project_doc_max_bytes`, padrão); o Claude Code avisa acima de
  40 000 caracteres por arquivo carregado no início da sessão
  (code.claude.com/docs/en/memory). Conferido na documentação oficial em 2026-12-23.
- `QUALITY.md`: no máximo **16 KiB**, porque o Dev e o Review o leem inteiro em toda sessão; o
  detalhe longo de uma stack vai para um `docs/regras/` do assunto, com uma linha na seção.
- Cada `docs/regras/*.md`: no máximo **8 KiB** (aviso; não é lido em toda sessão).
- Cada registro do histórico: no máximo **6 linhas**.
- `ABOUT.md`, se existir: no máximo **4 KiB**.

## Regra de vencimento

Vale a seção "Como mudar estas instruções": a regra que mudou é **substituída** no lugar, sem
acumular "mudou no ticket X", e a que não vale mais sai e vira um registro no histórico.

## Formato do histórico

Em `.nick/HISTORY.md`, o mais novo no topo:

```
## <AAAA-MM-DD> <ID-do-ticket> — <assunto curto>
- Decisão: <uma linha>
- Motivo: <uma ou duas linhas>
- Onde vale hoje: <docs/regras/x.md | AGENTS.md | removida>
```

## Como consultar o histórico

Todo `AGENTS.md` traz a seção "Histórico" do modelo: o `.nick/HISTORY.md` é consultado só em
caso de dúvida, por trecho (`grep` pelo ID do ticket ou pelo assunto), nunca inteiro.

## Arquivos globais

`~/.claude/CLAUDE.md` e `~/.codex/AGENTS.md` seguem as mesmas regras e limites, mas **só
mudam com autorização explícita do usuário**, em pedido separado. Nem o nick nem um ticket de
projeto os alteram.

## Regras de toda migração

- Conta como regra cada frase com nunca, sempre, só, deve ou não, e cada fato de arquitetura
  que evita um erro (ex: "o saldo é a soma dos movimentos"). Uma frase que mistura uma decisão
  antiga e uma regra atual vira dois itens: a regra continua nas instruções e só o motivo vai
  para o histórico (ex: "trocamos o X pelo Y em 2024; nunca use o X" dá a regra "nunca use o
  X" e o registro da troca).
- Fidelidade vem antes do tamanho: nunca encurte uma regra tirando o detalhe dela. Se não
  couber no limite, divida o arquivo do assunto ou pergunte ao operador.
  Mudar de lugar não é cortar: material de referência (lista de comandos, exemplos longos) sai
  inteiro do `AGENTS.md` para um `docs/regras/`.
- Classifique pelo risco antes do assunto: a regra cuja violação causa um dano que
  um revert não desfaz (perda ou vazamento de dado real, ação em produção, commit ou push sem
  aprovação, gasto) fica no `AGENTS.md`, mesmo que pertença a um assunto. A regra que
  um teste ou linter barra antes do push pode ficar no arquivo do assunto.
- Ao juntar uma regra do projeto a uma regra geral ou a um modelo da biblioteca, mostre na
  lista os dois textos lado a lado; o detalhe que só o projeto tem é acrescentado ao item,
  nunca descartado.
- Ao copiar um modelo da biblioteca, confira cada regra do modelo com o código: um conflito
  (ex: "toda listagem é paginada" e um endpoint de opções sem paginação) vai para o operador
  decidir entre adaptar a regra com a exceção do projeto, tirar a linha ou manter a regra e
  tratar o código como dívida.
- O texto antigo inclui a memória do Claude do projeto (a pasta `memory/` dele em
  `~/.claude/projects/`). Cada memória vai para um bloco "Memória do agente" da lista: regra do
  projeto sobe para as instruções; preferência pessoal vai para os arquivos globais, com
  autorização do operador; contexto que não é regra fica na memória. Conflito entre a memória
  e o texto antigo vai para o operador, e a memória que subiu sai dela pelas mãos dele.
- A migração não traduz: as regras do projeto ficam na língua em que estão, e as partes do
  padrão em PT-BR. Traduzir é decisão do operador.
- Confira a cobertura frase a frase: toda frase com regra do texto antigo aponta para um item
  da lista.

## Como migrar

Vale para o ticket de migração e para as limpezas seguintes:

1. Inventarie cada regra do texto antigo (`CLAUDE.md`, `ABOUT.md`, a memória do Claude do
   projeto ou equivalente),
   seguindo as "Regras de toda migração" acima.
2. Classifique cada uma em: *mantida no AGENTS.md*, *movida para o QUALITY.md*, *movida para
   docs/regras/x.md*, *virou registro no histórico* ou *removida* (com o motivo).
3. Reavalie as stacks do projeto, pelo código e pela STACK_DESCRIPTION: as seções de stack do
   `QUALITY.md` vêm dos modelos que o nick grava em `.nick/docs/<ID>/qualidade.md`; uma stack
   que entrou ganha a sua seção, uma que saiu perde a dela. As stacks do projeto sem seção
   naquele arquivo vão para um bloco "Stacks sem modelo no nick" da lista. Proponha a
   `STACK_DESCRIPTION` nova num bloco "Stacks do projeto" (a atual, a proposta e o motivo de
   cada diferença): o operador a aplica pelo Editar do nick, e nenhum agente escreve no
   `.nick/nick.conf`, porque o valor entra literal no prompt.
4. Grave essa lista em `.nick/docs/<ID>/regras-revisao.md` e espere o operador aprovar
   **antes** de apagar o texto antigo. Para cada stack sem modelo, ele decide: parar e
   acrescentá-la à biblioteca do nick, ou seguir sem ela (a próxima limpeza confere de novo).
5. Aplique a lista: crie o `AGENTS.md`, o `QUALITY.md`, os `docs/regras/*.md` e os registros;
   deixe o `CLAUDE.md` só com `@AGENTS.md`; remova o texto antigo.
6. Confira os limites acima e faça a prova de sessão real: com a última linha do `AGENTS.md`
   sendo `Fim das instruções: <ID>.` (texto visível: o Claude Code tira os comentários HTML
   antes de pôr as instruções no contexto), o operador abre no nick um agente de cada motor e
   pede, sem ler arquivos, a última linha das instruções do projeto; a resposta precisa trazer
   essa linha.

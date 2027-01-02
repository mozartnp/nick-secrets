# Motores de agentes

Basta instalar e autenticar um dos dois motores, [Claude](#claude) ou [Codex](#codex).
O Nick procura os programas no PATH ao iniciar. Depois de instalar um motor, reabra o Nick.

## Motores ativos e preferido

No módulo, pressione `c` para abrir **Configurações**. A escolha vale para todos os projetos.
No modo automático, ficam ativos os motores encontrados no PATH. Use `c` para alternar Claude
e `x` para alternar Codex. Pelo menos um deve ficar ativo. Use `m` para trocar o preferido e
`a` para voltar ao automático. A preferência volta a valer quando o motor é reativado.

Ao abrir ou vincular, confira o passo Motor. Sem sugestão, o Nick seleciona o preferido
(Claude se ambos estiverem ativos e você ainda não tiver escolhido). Se o motor indicado
estiver indisponível, o Nick explica o motivo e seleciona o primeiro ativo instalado.
Desativar um motor preserva a retomada dos agentes existentes enquanto ele estiver instalado.

Com um só motor, a revisão fica com o mesmo fornecedor do desenvolvimento. Se usar só Codex,
observe a versão mínima e as regras abaixo. Para retomar ou trocar a jail, o Nick precisa
localizar a sessão no índice local do Codex e encontrar o arquivo da conversa. O vínculo
também depende desse índice e arquivo. O comando `/clear` cria outra conversa e a retomada
pelo Nick volta à anterior.

## Claude

### Instalação e login

1. Instale o [Claude Code](https://claude.ai/code) e confira se `claude --version` funciona
   no seu terminal.
2. Execute `claude` fora do Nick e da jail e siga as instruções de login. Com a jail ativa,
   o Nick monta o estado do Claude para que o agente use essa mesma sessão de login.
3. No Nick, escolha **Claude** no passo do motor ao abrir o agente.

### Permissões

O Nick aplica suas [regras de permissão](../nick/src/claude/permissions.json) em todas as
sessões Claude que abre, dentro e fora da jail. As regras incluem ações bloqueadas e ações
que exigem confirmação. A etapa de Desenvolvimento usa o modo `auto` do Claude Code.

### Cota nas sessões do Nick

O Nick configura a status line pelo argumento `--settings` nas sessões que abre ou retoma.
Isso substitui a status line pessoal nessa sessão. As regras de permissão continuam iguais.
O comando grava temporariamente o JSON da status line em `.nick/uso/<sessão>.json`.
O Nick lê as cotas de cinco horas e sete dias, guarda apenas os percentuais e horários
no banco local e remove o arquivo ao encerrar o agente. Se o Claude omitir os limites,
a cota fica sem dados.

### MCPs do Jira e do Sentry

Configure os servidores que seu projeto usa no `.mcp.json` e habilite a opção correspondente
no Nick, `JIRA_ENABLED` ou `SENTRY_ENABLED`. Para autenticar um servidor com OAuth, abra
`claude` na raiz do projeto, fora da jail, e use `/mcp`. Assim, o Claude pode abrir o
navegador para concluir o login.

## Codex

### Instalação e login

1. Instale o Codex CLI pelo guia oficial: <https://developers.openai.com/codex>.
2. Faça o login uma vez, fora do nick e da jail, com `codex login`. Com a jail ligada, o agente usa esse mesmo
   login (a pasta `~/.codex` é montada na jail).
3. Confira a versão: `codex --version`. O nick exige a **0.174.0 ou mais nova** e recusa abrir o
   agente com uma versão menor ou que ele não consiga ler.
4. No Nick, escolha **Codex** no passo do motor ao abrir o agente.

### Permissões

O nick grava as próprias regras de permissão (deny e ask) em `~/.codex/rules/nick.rules` (ou em
`$CODEX_HOME/rules/nick.rules`; o `CODEX_HOME`, se usado, tem de ser um caminho absoluto) a cada abertura sem
a jail. Com a jail, elas ficam somente leitura dentro
dela. Os outros arquivos de `~/.codex/rules/` não são tocados.

### MCPs do Jira e do Sentry

Num projeto com `JIRA_ENABLED="true"` ou `SENTRY_ENABLED="true"`, o
agente Codex recebe o MCP correspondente. O login de cada MCP é feito uma vez, fora do nick e fora da
jail, e vale também dentro dela:

```bash
codex mcp login jira -c mcp_servers.jira.url="https://mcp.atlassian.com/v2/mcp" -c mcp_oauth_credentials_store="file"
codex mcp login sentry -c mcp_servers.sentry.url="https://mcp.sentry.dev/mcp" -c mcp_oauth_credentials_store="file"
```

O login fica em `~/.codex/.credentials.json`, e o Codex renova o token sozinho quando ele vence.

### Confiança no projeto

Se o projeto tiver uma pasta `.codex/`, o Codex pergunta se você confia nela. Ao confiar, a
configuração e os hooks dela passam a valer. O nick não responde por você.

Veja também o [guia do sandbox](ai-jail.md) e o [README](../README.md).

## Consumo

Na árvore, selecione um projeto, épico, ticket ou agente e pressione `u`. Use as setas,
PgUp, PgDn, Home e End para rolar. Esc fecha a tela. O Nick importa o histórico local ao
abrir, atualiza ao terminar um agente e a cada minuto enquanto houver um agente em execução.

A seta para cima indica entrada nova, cache indica entrada reaproveitada e a seta para baixo
indica saída. Claude e Codex contam tokens de formas diferentes: não compare os números entre eles.
No Claude, a entrada nova inclui escrita de cache. No Codex, o Nick subtrai da entrada a parte
lida do cache. “Sem dados” indica leitura indisponível. “Parcial” indica que faltou uma parte.

No ticket, a última mudança para Concluído marca a aprovação. O total já inclui as correções
de desenvolvimento depois do primeiro Review e os novos Reviews depois da primeira correção.
Uma reabertura volta a mostrar o total em andamento. A cota mostra o último percentual de cada
janela e a hora da observação. Depois da renovação da janela, a tela indica “sem dados recentes”.

## Qualidade e retrabalho

Pressione `u` no ticket para consultar rodadas, gravidades, intervenções por etapa,
reaberturas e alertas. No projeto, a mesma tecla mostra a linha de base por motor e
etapa. Uma mensagem após o prompt inicial ou uma interrupção conta como intervenção.

- **Claude** identifica mensagens pelo registro `user` com origem `human` e conteúdo
  textual ou em blocos, inclusive texto com imagem. O prefixo `[Request interrupted` identifica interrupções. Resultados de
  ferramentas, compactação, notificações e subagentes ficam de fora. Uma continuação
  mantém a contagem do agente.
- **Codex** usa os eventos `task_started` disparados por `user`, com deduplicação por
  `turn_id`, e `turn_aborted` com motivo `interrupted`. Instruções injetadas em
  `response_item` e execuções automáticas ficam de fora.

O nick lê até 1 MiB do arquivo de Review. Cada revisão efetiva acrescenta uma
entrada ao comentário `nick-review`. Revisões antigas podem ser estimadas pelos turnos
do operador, o que pode incluir perguntas. Uma gravidade desconhecida aparece como
“sem dados”. As métricas ficam na máquina, sem texto da conversa ou dos problemas.

Em `.nick/nick.conf`, `ALERT_FACTOR="2"` e `ALERT_MIN_TICKETS="8"` equivalem aos
padrões. O fator aceita ponto ou vírgula e precisa ser maior que 1. O mínimo é um
inteiro a partir de 3. O consumo soma entrada nova, cache reaproveitado e saída.
O alerta compara o valor com a mediana de outros tickets concluídos da mesma etapa,
projeto e motor. O retrabalho usa as rodadas do motor de Review e exige pelo menos
duas. Dados parciais, mediana zero ou histórico insuficiente impedem o alerta.

### Origem dos problemas

A partir da segunda rodada, o Review marca cada problema novo logo após a gravidade.
Por exemplo, `- (alta) (escapou) ...` indica que o defeito já existia na rodada anterior.
A marca `(correção)` indica que uma alteração posterior introduziu o defeito. Um problema
já relatado e ainda pendente fica sem marca.

No ticket, `u` mostra a contagem por rodada e a taxa de escape. Se dois problemas escaparam
e três vieram de correções, a taxa é 40% (2 de 5). Problemas sem marca aparecem à parte.
Sem problemas marcados, a taxa fica sem dados. A primeira rodada fica fora da taxa.

No projeto, `u` compara por motor os tickets concluídos com registros de origem em todas
as rodadas e os que não têm nenhum registro. Os mistos aparecem à parte. Uma aprovação
de primeira conta no grupo com marcas e tem zero problemas posteriores. Compare a mediana
de problemas depois da primeira rodada, as rodadas e o consumo até a conclusão. Como o
Review agora agrupa ocorrências por classe, os totais por gravidade podem cair só pelo
formato do relatório. O veredito exige oito tickets em cada grupo.

## Modelo e esforço por etapa

Na configuração do projeto (`c`), preencha os campos de modelo e esforço que quiser fixar.
Um exemplo de configuração em `.nick/nick.conf` é

```text
STAGE_MODELS="review:codex=gpt-6.3-astra"
STAGE_EFFORTS="review:codex=high; review:claude=high"
```

Separe as entradas com `;`. Use uma vez por campo cada combinação de etapa (`po`,
`tech_leader`, `development`, `review`) e motor (`claude`, `codex`). Ambos aceitam no
formulário `low`, `medium`, `high`, `xhigh` e `max`. O Codex também aceita `minimal` e
`ultra`. O motor confere a disponibilidade do modelo e do nível escolhido. Uma entrada
inválida impede salvar, abrir e retomar agentes de qualquer etapa até a correção.

O nick resolve cada campo separadamente. Primeiro usa o valor preenchido na variante
aceita, depois o da etapa e, se ambos estiverem vazios, o padrão do motor. O padrão
sorteado, a recusa e o vínculo de sessão usam a configuração da etapa. A retomada e a
troca de jail releem a configuração atual e mantêm os campos preenchidos da variante.

O cabeçalho mostra os parâmetros enviados que cabem sem cortar o aviso da jail.
O painel do agente parado mostra a última
abertura, com “padrão do motor” para campos vazios e “sem registro” para agentes antigos.
Mudanças dentro da conversa com `/model` não aparecem no painel e se perdem na retomada.

## Testar uma variante

No projeto, crie `.nick/variants/teste/variant.conf`. Use as cinco chaves abaixo
e escreva comentários em linhas próprias, como no `nick.conf`.

```text
ENGINE="claude"
STAGES="po,development"
MODEL=""
EFFORT="low"
ALTERNATE="true"
```

Use `claude` ou `codex` e separe as etapas por vírgulas, sem espaços.
As etapas disponíveis são `po`, `tech_leader`, `development` e `review`.
Deixe modelo ou esforço vazio para herdar a configuração da etapa. Para substituir
o prompt de um tipo, copie o template correspondente para a mesma pasta,
por exemplo `development.md`, e edite a cópia. Confira a prévia antes de abrir.
Um template próprio não recebe automaticamente as novas instruções dos templates do nick.
A pasta fica fora do Git. Para pausar os sorteios dessa variante, use
`ALTERNATE="false"`.

Ao escolher **Sessão nova**, o Nick sorteia entre o padrão e as variantes
ativas para a etapa e o motor. Você pode recusar a variante e seguir com o padrão.
O vínculo de uma conversa existente pula o sorteio. Ao abrir, retomar ou trocar
a jail, Claude recebe `--model` e `--effort`. Codex recebe `-c model="…"` e
`-c model_reasoning_effort="…"`. Só os parâmetros preenchidos são enviados.
O motor verifica se o modelo aceita o esforço escolhido.

Pressione `u` no projeto para comparar cada versão com o padrão sorteado. O
consumo total inclui as demais etapas, mesmo quando usam outro motor. Uma razão
de 0,80 indica que a mediana da variante foi 20% menor. Confira o intervalo de
90%, a qualidade e o número de recusas antes de decidir. O veredito é uma
sugestão. O Nick mantém o padrão até você decidir mudá-lo.

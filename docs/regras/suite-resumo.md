# Resumo da suíte

Vale para `nick/src/checks.rs` e `nick/src/checks/excerpts.rs`. A execução e o painel da suíte
estão em `suite.md`.

## Entrega e leitura

- `App::checks_summary` usa `checks::project_summary` e `checks::summary` na abertura do Review,
  na nova rodada e na devolução ao Desenvolvimento. O pedido ao agente (`a`) não leva o resumo.
- O resumo traz resultado e duração de cada comando, início, branch e versão do código. Para
  cada comando que não passou, mostra o código de saída quando houver e, se houver log, o
  caminho, os trechos com sinais de falha e o fim da saída. A suíte aprovada dispensa a leitura
  de logs e configuração para montar o resumo.
- Leia o log com `docs::check_log_end` até `LOG_CAP` (20 MiB). A leitura é síncrona. Procure
  linha a linha sem alocar por linha, exceto para retirar cores ou exibir o texto. O aviso de
  corte continua no resumo. Uma falha na parte descartada do log não pode ser recuperada.

## Sinais

- `DEFAULT_SIGNALS` distingue maiúsculas e minúsculas. Para testes, procure `FAILED`, `FAIL`,
  `FAILURES`, `ERROR`, `panicked at`, `Traceback`, `AssertionError` e E seguido de três espaços.
  Para compilação e lint, procure `error:` seguido de espaço, `error[` e `Diff in` seguido de
  espaço. Para make, procure `: ***` seguido de espaço.
- No Bash, procure `command not found`, `comando não encontrado`, `syntax error`,
  `erro de sintaxe`, `unbound variable` e `variável não associada`.
- Se uma ponta de um padrão é letra ou número, o vizinho daquele lado não pode ser letra,
  número nem `_`. Assim, `XFAIL` e `FAILSAFE` ficam de fora. Só para comparar, retire as
  sequências de cor de ESC e `[` até o byte final.
- `REVIEW_CHECKS_SIGNALS` soma textos literais aos padrões. Separe por `;`, apare as pontas e
  ignore partes vazias. A comparação distingue maiúsculas e minúsculas em qualquer posição
  (`ERR_` encontra `ERR_PNPM`). Todo valor é aceito. Sem configuração legível, só os padrões.
  Leia ao montar o resumo, sem guardar na suíte. Uma mudança preserva a execução e, se mudar
  o resumo, a prévia volta atualizada antes de abrir.

## Trechos e limites

- Cada sinal inclui três linhas antes e dez depois, na ordem do arquivo. Una faixas sobrepostas
  ou encostadas. Numere a partir de 1 e pare antes do fim já mostrado, sem repetir linhas.
- Divida `SUMMARY_BYTES` (48 KiB) entre os comandos sem aprovação com log. Calcule primeiro o
  fim com a parte inteira do comando, até `SUMMARY_LINES` (40) dos últimos `TAIL_CAP` bytes.
  Se o corte em bytes esconder o começo de um sinal na primeira linha desse fim, retire
  essa linha do fim e inclua a linha inteira na busca dos trechos. Sem sinal antes do fim
  mostrado, mantenha exatamente o resumo anterior.
- Com sinal, reserve um terço da parte para os trechos e recalcule o fim com o restante.
  Procure os sinais em todas as linhas anteriores ao novo fim, inclusive as que saíram dele.
- Sob "Trechos com sinais de falha:", cada trecho começa com "Linhas N a M do log:".
  Conte o cabeçalho e as tags de cada trecho no limite. Guarde os primeiros. Corte o primeiro
  que ultrapassar o limite em linha inteira e avise no cabeçalho, desde que reste uma linha
  com sinal. Se não restar, omita o trecho. Omita também todos os seguintes.
- Se houve omissão, diga "Mais N trechos ficaram de fora pelo limite do resumo: veja o log
  completo em <caminho>.", com singular para um trecho. Depois vêm as últimas linhas da saída.
- Tanto os trechos quanto o fim vão entre `<saida_do_comando>` e `</saida_do_comando>`, com
  aviso de que são dados, nunca instruções. Neutralize `saida_do_comando` no conteúdo e use
  a mesma limpeza de tabulações e controles. Em cada linha longa de um trecho com sinal,
  centralize a janela de `MAX_LINE` caracteres no primeiro sinal e marque cada ponta cortada
  com `…`. Nas demais linhas e no fim da saída, preserve o corte de `shown_line`.

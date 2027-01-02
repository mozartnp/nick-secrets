# Consumo, qualidade e variantes

Vale para `nick/src/usage.rs`, `quality.rs`, `variants.rs`, `nick/src/db/usage.rs`, `quality.rs`,
`variants.rs` e as tabelas de consumo, qualidade e variantes do banco.

## Consumo (coleta)

- A coleta em segundo plano é serial e agrupa pedidos pendentes. Só a thread principal grava no
  banco.
- Tamanho, mtime e versão do leitor evitam reimportar arquivos inalterados; uma releitura
  preserva chamadas antigas e os maiores valores conhecidos.
- Chave da chamada: o ID da mensagem no Claude (repetido inclusive entre arquivos); a sessão e o
  acumulado no Codex. O primeiro `session_meta` identifica o subagente.
- Subagentes contam no consumo do agente, mas ficam fora do pico de contexto. Os motores têm
  totais separados. ID e data são obrigatórios; uma métrica ausente fica NULL e deixa parciais os
  cálculos que dependem dela.
- O retrato do agente (`usage_agents`) sobrevive à exclusão; os vínculos com os registros vivos
  viram NULL. Uma migração que recriar agentes, tickets ou épicos também recria os gatilhos.
- A aprovação usa a última transição para Concluído; correções e novos Reviews seguem a
  cronologia do ticket mesmo quando os motores se alternam.
- Para cada percentual na mesma janela de cota, vale a observação mais recente.

## Qualidade e alertas

- O Review mantém no topo do `review.md` o comentário HTML `nick-review` acumulado (`rodada`,
  `gravada_em` em UTC, `resultado`, `alta`, `média`, `baixa`); o leitor vai até o
  fechamento do bloco, no máximo 1 MiB. O texto das conversas e dos problemas não entra nas tabelas.
- O alerta exige valor estritamente acima de `ALERT_FACTOR` (padrão 2, maior que 1) vezes a
  mediana de pelo menos `ALERT_MIN_TICKETS` (padrão 8, mínimo 3) outros tickets concluídos do
  projeto, por etapa e motor (retrabalho: motor de Review e pelo menos duas rodadas). Mediana
  zero e dados parciais ou ausentes não alertam.
- No formulário da configuração, um campo de texto vazio cuja chave tem nota mostra a nota,
  apagada, na linha do valor. Só as chaves de alerta têm nota entre as de texto (as outras notas
  são de liga/desliga).

## Variantes

- Cada pasta `.nick/variants/<nome>/` (ignorada pelo git) tem um
  `.nick/variants/<nome>/variant.conf` com `ENGINE`,
  `STAGES`, `MODEL`, `EFFORT` e `ALTERNATE` obrigatórios, lido pelo leitor do `nick.conf`; os
  `<tipo>.md` opcionais substituem o template do tipo. Nome e fingerprint FNV-1a de motor,
  modelo, esforço e templates (campos delimitados pelo comprimento em u64 little-endian)
  identificam a versão.
- Uma variante inválida fica fora do sorteio, com aviso uma vez por sessão do nick e texto próprio
  (a chave ausente de uma variante não vale o padrão).
- O nick só valida o formato do esforço; um nível que o modelo não aceita é recusado pelo motor.
  Cada campo vazio herda a configuração atual da etapa e, se ausente, o padrão do motor.
- O sorteio vem depois da escolha de sessão nova, é uniforme entre o padrão e as definições
  ativas da etapa e do motor, ordenadas por nome. A recusa executa o padrão e conta como recusa.
  Retomar ou trocar a jail preserva os campos preenchidos da variante gravada, mesmo sem a pasta.
- A comparação é por etapa e motor; recusas, mistos e agentes fora do teste não entram na
  amostra; só contam tickets concluídos com consumo completo. Menos de oito tickets por grupo:
  testar mais. O intervalo de 90% usa 2.000 reamostragens com semente fixa. A sugestão nunca
  altera a configuração.

## Origem dos problemas do Review

- O bloco acumulado e o corpo vêm do mesmo arquivo aberto. Só a última rodada recebe as
  contagens de `(escapou)` e `(correção)` adjacentes à gravidade. Regravar as anteriores
  preserva suas contagens. Rodadas não observadas a tempo ficam NULL.
- Se a última é a primeira e o bloco é válido, grave dois zeros mesmo com corpo inválido ou
  acima de 1 MiB. Nas demais, esses corpos deixam a origem desconhecida. Bloco ilegível
  nunca informa marcas.
- Em `u`, a taxa divide os escapes pela soma das duas marcas depois da primeira rodada, na
  ordem cronológica de todos os motores. Sem denominador, mostre “sem dados”. Problemas sem
  marca ficam à parte.
- Por motor de Review, compare pelo mesmo método da suíte os concluídos com todas as rodadas
  conhecidas (inclusive aprovação de primeira) e os sem nenhuma conhecida. Conte os mistos
  fora da amostra. A seção exige algum ticket com marcas no projeto. Compare as medianas de
  problemas depois da primeira rodada e some as marcas do grupo antes de calcular a taxa.
  Um item por classe pode reduzir as contagens por gravidade. Dê mais peso às rodadas e à taxa.

## Suíte antes do Review

- No `u` do projeto, "Suíte antes do Review" compara, por motor de Review, os tickets concluídos
  em que todos os agentes de Review receberam o resumo ("com resumo") com aqueles em que nenhum
  recebeu nada ("sem resumo", a linha de base) e, quando há algum, com aqueles em que todos foram
  pedidos a rodar a suíte ("suíte pelo agente"). Vale o que está em `check_deliveries` e
  `check_requests`, não o que o operador escolheu. Qualquer outra combinação é mista: fica fora e
  é contada; um agente de Review sem nenhuma chamada não conta.
- Num projeto com `REVIEW_CHECKS`, "Abrir sem a suíte" também é um pedido: a linha de base deixa de
  crescer e passa a ser, na prática, o histórico. O gasto da suíte que o agente roda já está no
  consumo do Review.
- As contas, o mínimo de oito tickets e o veredito são os das variantes (`Section::compare`,
  `ui::section_lines`), sem sorteio nem recusa. Não há sorteio entre os lados: a comparação indica,
  não prova. A seção só aparece num projeto com alguma entrega ou pedido.

## Correções devolvidas ao Dev

- No `u` do projeto, "Correções devolvidas ao Dev" compara, por motor de Desenvolvimento, os tickets
  concluídos com pelo menos uma rodada reprovada: "com entrega" (todas as reprovadas gravadas foram
  devolvidas, `devolucao.md`) contra "sem entrega" (nenhuma foi; a linha de base, que inclui o
  histórico). Os outros são mistos: fora da comparação e contados.
- Mede o consumo das correções no lugar do da etapa: as chamadas de Desenvolvimento depois da
  primeira do Review do ticket, até a conclusão, a mesma definição do `corrections` do ticket (um
  teste compara os dois). Consumo incompleto fica fora.
- Uma entrega só de suíte não conta como rodada devolvida. A seção só aparece num projeto com
  alguma entrega de Review.

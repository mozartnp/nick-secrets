# Validação e limpeza das instruções

Vale para `nick/src/instructions.rs` (`check`, `warnings`, `validation_text`, `alert`, `Limits`),
`nick/src/instructions/limpeza_tech_leader.md`, o comando `nick instructions validate` e o alerta
do `i` na TUI. As regras do padrão em si ficam em `padrao-instrucoes.md`.

- A validação é o comando `nick instructions validate [<projeto>]` (sem `<projeto>`, o cwd): nome
  em inglês, saída em PT-BR, sem IA, sem banco e sem escrita (nem a pasta de estado). Sai com 0
  (passou), 1 (falhou) ou 2 (erro de uso). O comando, o diálogo `i` e os `validacao-*.txt` usam o
  mesmo texto (`validation_text`); não há script copiado para o projeto.
- Três níveis: falha (código 1; o Concluído não registra), aviso (não falha) e alerta (o
  vermelho). Uma falha nova endurece o gate do Concluído de propósito.
- Limite de leitura de cada motor, sobre o que aquele motor carrega sozinho no início da sessão
  (o `QUALITY.md` e os `docs/regras/` ficam de fora): Codex, `CODEX_READ_MAX_BYTES` (32 KiB, o
  `project_doc_max_bytes` padrão) do `AGENTS.md`, ou do `CLAUDE.md` sem `AGENTS.md`; Claude,
  `CLAUDE_READ_MAX_CHARS` (40 000 caracteres Unicode por arquivo, o aviso do `/status`). A fonte e
  a data ficam no comentário das constantes e na frase do padrão; ao reconferir, troque as duas.
- Texto repetido: só linhas de 30 caracteres ou mais, fora título, comentário, cerca, separador,
  `@AGENTS.md` e sentinela. Entre `AGENTS.md` e `CLAUDE.md` é falha; entre `AGENTS.md`,
  `QUALITY.md` e `docs/regras/*.md` é aviso, um por par.
- Indicação quebrada (falha, uma por indicação) em `AGENTS.md`, `CLAUDE.md`, `QUALITY.md` e
  `docs/regras/*.md`; o `HISTORY.md` fica de fora. Comentários HTML e blocos cercados não contam;
  não é candidato o texto que começa com `!` ou `@` (fora a linha de importação), nem o que tem
  `(`, `)` ou `=`, nem os arquivos do próprio padrão. O caminho vale achado na raiz, na pasta do
  arquivo ou como final do caminho de qualquer arquivo ou pasta do projeto (varredura só quando
  preciso, e nunca no recálculo do alerta: `Scope::WithoutReferences`). Num repositório, o final
  é procurado só no que o git não ignora (`snapshot::project_files`), e vale também o que o
  `.gitignore` cobre a partir da raiz ou da pasta do arquivo, mesmo sem existir
  (`snapshot::ignored_paths`): o resultado é o mesmo num clone novo. Fora do git, o disco todo
  (sem `.git` e sem seguir link); se o git falhar, nada conta como coberto.
  Para citar um arquivo de fora do projeto, escreva o ponto de partida (`~/`, `<projeto>/`). Um
  destino que, com os `..` resolvidos sem o disco, sai da raiz é quebrado: a validação nunca lê
  fora do projeto. Um trecho entre crases que quebra de linha continua na seguinte, até
  uma linha em branco ou uma cerca.
- Texto do padrão que falta (falha, uma por item, na ordem do padrão): cada item de
  `quality_rules()` no `QUALITY.md` e de `change_rules_section()` no `AGENTS.md`, só quando o
  arquivo existe. Vale o item com espaços normalizados e um detalhe do projeto antes ou depois;
  o nick nunca reescreve esses arquivos.
- Crescimento: contam `AGENTS.md`, `CLAUDE.md`, `QUALITY.md` e `ABOUT.md` (o `fingerprint` grava
  sempre as quatro chaves, `bytes: 0` e `id` vazio para ausente); compara só os nomes do "depois"
  da última limpeza, em inteiro por cento arredondado para baixo; base 0 não alerta.
- Alerta (`alert`, pura, com a data de hoje como parâmetro): motivos na ordem limite de motor →
  nunca feita → dias (data UTC) → crescimento. As outras falhas não acendem o vermelho. Limites
  por projeto: `INSTRUCTIONS_CLEANUP_DAYS` (≥ 1, vazio 90) e `INSTRUCTIONS_CLEANUP_GROWTH` (1 a
  1000, vazio 25); inválido usa o padrão e diz isso.
- O vermelho aparece sempre com texto: linha no painel do projeto, `i instruções (limpeza
  pendente)` na ajuda (só o item em vermelho) e a linha abaixo do estado no diálogo. Sem alerta,
  painel e ajuda ficam como antes. O cálculo fica em `Row::instructions_alert`, refeito ao ler a
  configuração (com os limites da mesma leitura), ao abrir o diálogo, depois das escritas dele e
  depois de um Concluído (ou da saída de um) do ticket marcado; nunca a cada tecla (como o
  `Row::jira_url`).
- Ticket de limpeza: o tipo (`migration` ou `cleanup`) fica na coluna `kind` de
  `instruction_cleanups`, e só ele escolhe o brief (o título é editável). Botão da migração quando
  a conferência falha e não há limpeza registrada; nos outros casos, sem ticket marcado aberto, o
  da limpeza. O brief da limpeza manda propor em `.nick/docs/<ID>/regras-revisao.md` e
  parar até o operador aprovar; arquivos globais ficam de fora.
- O nick roda a validação antes (na criação do ticket marcado: `before_check` e
  `.nick/docs/<ID>/validacao-antes.txt`) e depois (no Concluído aprovado: `after_check` e
  `.nick/docs/<ID>/validacao-depois.txt`); falha ao gravar o `*.txt` só vira nota na barra. A
  mensagem do Concluído traz a redução e o consumo do ticket (`usage::consumption_text`), ou
  "consumo ainda sem dados"; um erro do banco aparece como `não lido (<erro>)`, nunca como "sem
  dados", e um erro ao ler a última limpeza vai para a barra, nunca como "nunca foi feita".

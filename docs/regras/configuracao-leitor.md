# Leitura e avisos do `nick.conf`

Vale para o leitor da configuração (`nick/src/config.rs`: `load`, `locate`, `update`) e para os
avisos que ele escreve. O resto da configuração está em `docs/regras/configuracao.md`.

## Gramática

- Leitura por `CHAVE="valor"`, sem executar nada. Depois de tirar espaços e tabs do começo e do
  fim da linha (o que também remove o `\r` de CRLF), só é aplicada uma linha `CHAVE="valor"`
  com `CHAVE` no registro (comparação exata) e `valor` sem aspas duplas dentro. O valor é
  guardado literalmente, sem expansão de `$VAR`, `$(...)`, crase ou escape, e o nome vem sempre
  do registro, nunca do arquivo.
- Todo o resto é ignorado em silêncio: comentários, linhas em branco, comandos e chaves
  desconhecidas.
- A exceção é uma linha de chave conhecida fora do formato: a que começa com `CHAVE=`
  (`JIRA_ENABLED=true`, `JIRA_ENABLED="true" && touch x`, `JIRA_ENABLED="true" # comentário`) e
  as formas "quase certas" `export CHAVE=...` e `CHAVE = ...`/`CHAVE ="..."`. Ela é ignorada
  com um único aviso, com arquivo e número da linha; essas formas continuam não aceitas.
  `STACK_DESCRIPTION_EXTRA = "x"` continua sendo chave desconhecida, sem aviso.
- Aspas simples, valores sem aspas e comentário no fim da linha ficam de fora de propósito,
  para a gramática ser pequena e fácil de testar.

## Avisos

- Nenhum aviso interrompe: a configuração continua utilizável, com a chave no padrão dela.
- Chave ausente: toda chave do registro deve estar no arquivo, mesmo as que o projeto não usa.
  As ausentes geram um único aviso, com o caminho do arquivo e a linha a adicionar para cada
  uma, na ordem do registro. A ausente vale como vazia, e vazio funciona como o padrão da
  chave; o cabeçalho diz "cada chave ausente funciona como o valor sugerido abaixo", e não que
  as opções ficam desligadas (seria falso para `TDD_ENABLED` e
  `REVIEW_CHECKS_VENV_ENABLED`).
- Valor inválido: as chaves liga/desliga aceitam só `"true"`, `"false"` e `""`. Outro valor
  (`"TRUE"`, `"True"`, `"sim"`) gera um aviso por linha, com arquivo, linha, chave, valor,
  valores aceitos e o efeito: "a opção está desligada." ou, quando a chave tem nota, a nota.
- O valor inválido continua guardado literal: nas flags opt-in só `"true"` exato liga, e a
  `TDD_ENABLED` e a `REVIEW_CHECKS_VENV_ENABLED` só desligam com `"false"` exato.
- Presença: conta como presente a linha válida com qualquer valor, inclusive inválido, e a linha
  fora do formato (as duas já têm aviso próprio). Conta como ausente a linha comentada, a chave
  de nome parecido (`JIRA_ENABLED_OLD`), o nome digitado errado (`JIRA_ENABLE`) e o arquivo
  vazio.
- O aviso de chave ausente é um bloco só, e só a primeira linha começa com `Aviso:` (os testes
  contam avisos por ela). Cada chave vem numa linha `  CHAVE="padrão"`, e a nota, quando
  existe, numa linha de comentário antes dela, nunca no fim da linha: assim o bloco pode ser
  colado no arquivo como está.
- O aviso de valor inválido vale só para linhas que o leitor aceitou: uma linha fora do formato
  recebe só o aviso de formato, mesmo que o valor também seja ruim (`JIRA_ENABLED=TRUE`).
- A linha sugerida usa o padrão do registro e é idêntica à do esqueleto (um teste confere).
- Os avisos não sugerem recriar a configuração (apagaria os valores preenchidos) e não mostram
  o valor de `STACK_DESCRIPTION` (texto livre, pode trazer nome de cliente ou pista de
  infraestrutura).
- Os avisos trocam os caracteres de controle do valor por `?` antes de imprimir (o valor vem de
  um arquivo que outro time pode editar e vai direto ao terminal), sem trocar letras
  acentuadas; a troca vale só para o texto do aviso, e o valor guardado continua bruto.
- `PRODUCTION_ENABLED` tem nota própria nos avisos: diz que a pergunta de impacto em produção
  está desligada no prompt do PO e mostra as duas saídas (`"true"` para ligar, `"false"` para
  manter desligada). A nota não repete a pergunta literal ("Existe impacto em produção?"): as
  checagens de ponta a ponta procuram essa frase para saber se ela chegou ao prompt. O aviso é
  permanente, sem data nem flag para desligar.
- A nota da `TDD_ENABLED` diz que a TDD continua ligada e que `"false"` é só para projeto sem
  testes automatizados; aparece antes de `TDD_ENABLED="true"` no aviso de ausente e no fim do
  aviso de valor, no lugar de "a opção está desligada.".

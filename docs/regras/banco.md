# Banco do nick (SQLite)

Vale para `nick/src/db/`. As regras gerais de banco e de SQLite estão no `QUALITY.md` (seções
"Banco de dados" e "SQLite").

- A versão do esquema é o `PRAGMA user_version`. A migração N (o item N-1 da lista estática e
  ordenada de `migrations.rs`) leva o banco da versão N-1 para a N. Cada migração pendente roda
  numa transação junto com o novo `user_version`: se falhar, nada dela fica, e o `nick` sai com a
  mensagem e o código 1. Sem crate de migração.
- O `migration_1_is_pinned` guarda a regra "migração publicada nunca é editada" (`QUALITY.md`,
  "Banco de dados"): fixa o texto das migrações publicadas e o tamanho da lista; se ele falhar,
  desfaça a edição e escreva uma migração nova no fim da lista.
- Toda conexão liga `PRAGMA foreign_keys` e define o `busy_timeout` (`Db::open_with`; testes
  `foreign_keys_are_on` e `the_busy_timeout_is_set`).
- O `PRAGMA foreign_keys` é ignorado dentro de uma transação: só quando há migração pendente, a
  FK é desligada antes do laço; cada migração roda na sua transação, e o
  `PRAGMA foreign_key_check` roda antes do `user_version` e do commit (qualquer linha recusa a
  migração com `referência quebrada na tabela <tabela> (para <pai>)`); depois do laço a FK volta
  ligada, também quando uma migração falha. Uma reconstrução de tabela segue o procedimento de 12
  passos do SQLite e recria os gatilhos que caem com a tabela.
- Uma migração que reconstrói tabela tem teste da versão anterior para a nova com o banco
  populado, conferindo todos os `id` e campos, `foreign_key_check` e `integrity_check` vazios.
- O SQLite não altera `NOT NULL`, `CHECK` nem FK: mudar um deles é reconstruir a tabela. A tabela
  `agents` tem um dono só, `CHECK ((ticket_id IS NULL) <> (epic_id IS NULL))`, e um agente de
  épico é só de PO ou de Tech Leader.
- Um épico nunca é apagado sozinho, só com o projeto (`REFERENCES epics(id)` sem `ON DELETE`);
  apagar o projeto apaga os tickets pelo cascade.
- Instantes gravados pelo SQL em RFC 3339 UTC (`strftime('%Y-%m-%dT%H:%M:%SZ','now')`), sem crate
  de data. Caminhos são `TEXT`: um caminho que não é UTF-8 é recusado no cadastro.
- Literais de estado de agente só no `AgentState::key()` (`no_state_literal_outside_the_enum`), e
  nenhum `"ended"`/`'ended'` em `nick/src/` fora do `db/migrations.rs`
  (`no_rust_source_writes_the_state_ended`).
- Um erro inesperado do banco com a TUI aberta vira `Erro no banco do nick: <erro>.` na barra, e a
  TUI continua.

## SQLite

Vale para: <pastas ou extensões do projeto>

- `PRAGMA foreign_keys = ON` em toda conexão: vem desligado.
- Com mais de um processo, `journal_mode = WAL` e `busy_timeout`.
- Escritas em lote numa transação explícita; ler e escrever de forma atômica com
  `BEGIN IMMEDIATE`.
- A versão do schema em `PRAGMA user_version`, com as migrações em ordem.
- Tabelas `STRICT` quando possível; datas em texto ISO-8601 UTC.
- Quem só lê abre só leitura (`mode=ro`).

Fonte: SQLite docs: "Foreign Key Support", "Write-Ahead Logging", "PRAGMA Statements", "STRICT
Tables" e "Isolation" (sqlite.org).

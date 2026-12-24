## PostgreSQL

Vale para: <pastas ou extensões do projeto>

- `timestamptz` para instantes, `numeric` para dinheiro, `text` em vez de `varchar(n)` sem
  motivo.
- Em tabela grande em produção, `CREATE INDEX CONCURRENTLY`; índice parcial ou composto
  quando o filtro pede.
- Migração que reescreve ou trava tabela grande é planejada e dividida em passos.
- Conexões por pool, não uma conexão nova por requisição.
- Consulta lenta se investiga com `EXPLAIN (ANALYZE, BUFFERS)`.

Fonte: PostgreSQL docs ("Date/Time Types", "CREATE INDEX", "Using EXPLAIN") em postgresql.org;
PostgreSQL wiki, "Don't Do This".

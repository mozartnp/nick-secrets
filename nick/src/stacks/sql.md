## Banco de dados

Vale para: <pastas ou extensões do projeto>

- Nunca monte SQL com texto do usuário: use parâmetros ou o ORM.
- Toda mudança de schema numa migração versionada, aplicada em ordem e testada; nunca edite
  uma migração já aplicada.
- O que precisa ser atômico fica numa transação, e a transação é curta.
- Restrições no banco (chave estrangeira, `NOT NULL`, `UNIQUE`, `CHECK`), não só na aplicação.
- Índice nas colunas de filtro, junção e ordenação frequentes; meça com `EXPLAIN` antes de
  otimizar.
- Traga só as colunas e linhas necessárias e pagine listagens; nada de uma consulta por item
  (N+1).
- Instantes em UTC; dinheiro em tipo decimal, nunca ponto flutuante.

Fonte: OWASP "SQL Injection Prevention Cheat Sheet" (cheatsheetseries.owasp.org); documentação
do PostgreSQL e do SQLite ("Constraints", "Indexes", "EXPLAIN").

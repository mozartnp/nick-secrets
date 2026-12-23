Este é o ticket de migração das instruções do projeto para o padrão AGENTS.md, criado pelo nick.
O padrão inteiro está em `docs/regras/instrucoes.md`: leia-o antes de planejar e siga a seção
"Como migrar".

O plano deve prever, nesta ordem:

1. O inventário de cada regra do texto antigo (`CLAUDE.md`, `ABOUT.md` ou equivalente), sem
   deixar nenhuma de fora.
2. A lista `.nick/docs/<ID do ticket>/regras-revisao.md` (o mesmo ID do plano), com cada regra
   classificada como mantida no `AGENTS.md`, movida para `docs/regras/<assunto>.md`, virou
   registro no `.nick/HISTORY.md` ou removida, e o motivo de cada uma.
3. Uma parada: o Dev grava a lista e espera o operador aprovar **antes** de apagar qualquer
   texto antigo.
4. A aplicação da lista aprovada: o `AGENTS.md` com as regras que valem sempre e o índice dos
   `docs/regras/*.md`; o `CLAUDE.md` só com a linha `@AGENTS.md`; os registros do
   `.nick/HISTORY.md` no formato do padrão; a remoção do texto antigo e das citações a ele.
5. A última linha do `AGENTS.md`: `<!-- fim das instruções: <ID do ticket> -->`.
6. Os limites: `AGENTS.md` + `CLAUDE.md` com no máximo 16 KiB, cada `docs/regras/*.md` com
   no máximo 8 KiB, `ABOUT.md` (se ficar) com no máximo 4 KiB, cada registro do histórico com
   no máximo 6 linhas.
7. A prova de sessão real, nos dois motores: sem ler arquivos, a sessão cita a última linha
   das instruções que recebeu, e a resposta traz a linha do item 5.
8. A conferência do Review: cada item da lista aprovada tem destino, e nenhuma regra se
   perdeu.

Não mude código de produção neste ticket: só instruções, regras e histórico. No Concluído, o
nick confere as instruções e só registra a limpeza se a conferência passar.

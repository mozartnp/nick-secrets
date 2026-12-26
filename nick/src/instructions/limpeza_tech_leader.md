Este é o ticket de limpeza das instruções do projeto, criado pelo nick. O projeto já segue o
padrão AGENTS.md; a limpeza tira o que venceu, o que se repete e o que está no lugar errado.
O padrão inteiro está em `.nick/docs/<ID do ticket>/instrucoes.md`, gravado pelo nick ao abrir
este formulário: a seção "Como migrar" dele vale também para as limpezas.

As "Regras de toda migração", no texto do padrão desta versão do nick, valem para a limpeza:

${MIGRATION_RULES}
O plano traz, nesta ordem:

1. A leitura da validação feita pelo nick na criação do ticket,
   `.nick/docs/<ID do ticket>/validacao-antes.txt` (uma linha `FALHA:` ou `AVISO:` por item),
   e do padrão em `.nick/docs/<ID do ticket>/instrucoes.md`, seção "Como migrar".
2. A releitura do `AGENTS.md`, do `CLAUDE.md`, do `QUALITY.md`, dos `docs/regras/*.md` (e do
   `ABOUT.md`, se houver) atrás de conteúdo vencido, repetido ou no lugar errado: o que a
   validação apontou e o que as stacks pedem. As seções de stack do `QUALITY.md` vêm dos
   modelos que o nick gravou em `.nick/docs/<ID do ticket>/qualidade.md`: uma stack que entrou
   ganha a sua seção, uma que saiu perde a dela; ponha os blocos "Stacks sem modelo no nick" e
   "Stacks do projeto" do padrão. O `QUALITY.md` traz as "Regras gerais que todo QUALITY.md
   traz" do padrão, iguais (uma regra do projeto juntada a uma delas fica no texto do padrão,
   com o detalhe do projeto antes ou depois), no texto desta versão do nick:

${QUALITY_RULES}
3. A proposta em `.nick/docs/<ID do ticket>/regras-revisao.md`, uma linha por mudança: mantida,
   movida para o `QUALITY.md`, movida para `docs/regras/<assunto>.md`, movida para o
   `.nick/HISTORY.md` ou removida, cada uma com o motivo. Se nada precisar mudar, a proposta diz
   "nada a mudar", com o motivo.
4. Uma parada: o Dev grava a proposta e espera o operador aprovar **antes** de mudar qualquer
   arquivo de instrução.
5. A aplicação da proposta aprovada. A validação final é a do nick, no Concluído: ele só
   registra a limpeza se a conferência passar. Se o comando `nick` existir na sessão (sem
   jail), rode `nick instructions validate` e anexe a saída ao relatório; na jail, o agente não
   alcança o binário.
6. Os limites do padrão: `AGENTS.md` + `CLAUDE.md` com no máximo 16 KiB, o `QUALITY.md` com
   no máximo 16 KiB, cada `docs/regras/*.md` com no máximo 8 KiB, `ABOUT.md` (se ficar) com no
   máximo 4 KiB, cada registro do histórico com no máximo 6 linhas.

Os arquivos globais (`~/.claude/CLAUDE.md` e `~/.codex/AGENTS.md`) ficam de fora sem uma
autorização separada do operador. Não mude código de produção neste ticket: só instruções,
regras e histórico.

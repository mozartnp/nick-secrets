Este é o ticket de migração das instruções do projeto para o padrão AGENTS.md, criado pelo nick.
O padrão inteiro está em `.nick/docs/<ID do ticket>/instrucoes.md`, gravado pelo nick ao abrir
este formulário: leia-o antes de planejar e siga a seção "Como migrar". Ele não é copiado para
o projeto: o que vale depois da migração vai no `AGENTS.md`.

As "Regras de toda migração", no texto do padrão desta versão do nick:

${MIGRATION_RULES}
O plano traz, nesta ordem:

1. O inventário, feito agora e não deixado para o Dev: faça você mesmo o inventário de cada
   regra do texto antigo (`CLAUDE.md`, `ABOUT.md`, a memória do Claude do projeto ou
   equivalente), uma linha por regra, e grave o rascunho da lista do item 2 junto com o plano.
   Confira o rascunho contra o texto antigo frase a frase (com um script, se ajudar) e ponha no
   plano, antes das seções finais que o template pede, a linha
   "Cobertura: N frases com regra, 0 sem destino", com as que você não soube classificar.
2. A lista `.nick/docs/<ID do ticket>/regras-revisao.md` (o mesmo ID do plano), com cada regra
   classificada como mantida no `AGENTS.md`, movida para o `QUALITY.md` ou para
   `docs/regras/<assunto>.md`, virou registro no `.nick/HISTORY.md` ou removida, e o motivo de
   cada uma. As regras de código (estilo, linguagem, framework) ficam num bloco "Qualidade do
   projeto", com destino no `QUALITY.md`: nenhuma sai como removida por "as regras gerais já
   cobrem", a menos que seja equivalente de fato, e o que um formatador ou linter já confere
   vira uma linha "Rode `<comando>` antes de entregar". Nas seções de stack do `QUALITY.md`,
   transcreva as regras de código que o projeto já escreveu, com o detalhe dele (ex: nunca
   comparar com o número cru de um `IntegerChoices`), sem trocá-las por um texto genérico.
   As seções de stack vêm dos modelos que o nick gravou em
   `.nick/docs/<ID do ticket>/qualidade.md`, pela STACK_DESCRIPTION e pelos arquivos do
   projeto: confira as stacks com o código, e liste num bloco "Stacks sem modelo no nick" as
   que o projeto usa e não têm seção ali, para o operador decidir na parada se acrescenta a
   stack ao nick antes de seguir ou segue sem ela. Ponha também o bloco "Stacks do projeto",
   com a `STACK_DESCRIPTION` atual, a proposta e o motivo de cada diferença: o operador a
   aplica pelo Editar do nick, e ninguém escreve no `.nick/nick.conf`.
3. Uma parada: o Dev confere o rascunho, grava a lista final e
   espera o operador aprovar **antes** de apagar qualquer texto antigo.
4. A aplicação da lista aprovada: o `AGENTS.md` com as regras que valem sempre, a seção "Como
   mudar estas instruções" do padrão e o índice dos `docs/regras/*.md`; o `QUALITY.md` com as
   "Regras gerais que todo QUALITY.md traz" do padrão (quando o projeto já tiver uma
   regra equivalente a uma delas, junte as duas numa só, no texto do padrão, sem perder o
   detalhe próprio do projeto), a seção "Ferramentas" e uma seção por stack do projeto,
   cada uma com "Vale para: <pastas ou extensões>"; o `CLAUDE.md` só com a linha
   `@AGENTS.md`; os registros do `.nick/HISTORY.md` no formato do padrão; a remoção do texto
   antigo e das citações a ele.
   As "Regras gerais que todo QUALITY.md traz", no texto do padrão desta versão do nick:

${QUALITY_RULES}
5. A última linha do `AGENTS.md`, em texto visível: `Fim das instruções: <ID do ticket>.`
   (o Claude Code tira os comentários HTML antes de pôr as instruções no contexto).
6. Os limites: `AGENTS.md` + `CLAUDE.md` com no máximo 16 KiB, o
   `QUALITY.md` com no máximo 16 KiB, cada `docs/regras/*.md` com no máximo 8 KiB, `ABOUT.md`
   (se ficar) com no máximo 4 KiB, cada registro do histórico com no máximo 6 linhas.
7. A prova de sessão real, nos dois motores: o operador faz a prova, abrindo no nick um agente
   de cada motor que, sem ler arquivos, cita a última linha das instruções que recebeu; a
   resposta traz a linha do item 5. Se o Dev não conseguir abrir as sessões, registra a prova
   como pendente para o operador, sem improvisar.
8. A conferência do Review: toda frase com regra do texto antigo aponta para um item da
   lista aprovada, cada item tem destino e, em cada item juntado, os termos próprios do projeto
   aparecem no destino; achar uma palavra-chave não basta. E nenhuma regra aparece duas vezes
   nas instruções.

Não mude código de produção neste ticket: só instruções, regras e histórico;
trocar um comentário que cita o texto antigo pode, mudar comportamento não. Sem código, o
teste que vem antes são os scripts de conferência. No Concluído, o nick confere as instruções
e só registra a limpeza se a conferência passar.

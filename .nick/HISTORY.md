# Histórico de decisões

Decisões antigas e seus motivos. Não é regra vigente: a regra de hoje está no `AGENTS.md` ou
em `docs/regras/`. Um registro por decisão, o mais novo no topo, com no máximo 6 linhas:

```
## <AAAA-MM-DD> <ID-do-ticket> — <assunto curto>
- Decisão: <uma linha>
- Motivo: <uma ou duas linhas>
- Onde vale hoje: <docs/regras/x.md | AGENTS.md | removida>
```

Consulte por trecho (ex: `grep -n -A5 'NS-41' .nick/HISTORY.md`), nunca o arquivo inteiro.
O texto completo das decisões até a migração para este padrão (NS-92) está em
`git show 613543c:ABOUT.md`; busque nele pelo ID do ticket.

## 2027-01-01 NS-111 — Campos vazios da variante
- Decisão: um campo vazio da variante usava o padrão do motor.
- Motivo: ao fixar o esforço por etapa, isso faria uma variante só de template mudar também
  o esforço e distorcer a comparação.
- Onde vale hoje: docs/regras/metricas.md

## 2027-01-01 NS-111 — Alcance da correção
- Decisão: a devolução pedia para corrigir só o que estava listado.
- Motivo: ocorrências da mesma classe no código do ticket voltavam uma a uma no Review.
- Onde vale hoje: docs/regras/devolucao.md

## 2026-12-31 NS-112 — Falhas no meio do log
- Decisão: o resumo mostrava só as últimas 40 linhas de cada comando que não passou.
- Motivo: no NS-108, as suítes seguintes empurraram a falha para fora do resumo. Os trechos
  numerados recuperam o teste e a asserção dentro do mesmo limite de saída.
- Onde vale hoje: `docs/regras/suite-resumo.md`

## 2026-12-31 NS-110 — escolha do Desenvolvimento na devolução
- Decisão: o `b` deixou de limitar a entrega ao último Desenvolvimento não arquivado.
- Motivo: abrir outro agente impedia o anterior de receber as próximas rodadas. Agora o
  operador escolhe o destino e o nick sugere quem recebeu a última devolução.
- Onde vale hoje: docs/regras/devolucao.md

## 2026-12-29 NS-108 — o `b` da suíte passou a entregar
- Decisão: o `b` do nó da suíte (NS-96) só gravava a decisão "devolvida ao Dev"; agora leva o resultado ao agente e só grava com a entrega feita.
- Motivo: o registro dizia que o Dev tinha recebido algo que o operador ainda ia copiar à mão, e cancelar era impossível.
- Onde vale hoje: docs/regras/devolucao.md

## 2026-12-29 NS-109 — "Abrir sem a suíte" virou um pedido ao agente
- Decisão: abrir o Review sem a suíte do nick passou a pedir que o agente a rode; antes o prompt saía sem nada sobre ela.
- Motivo: sem o pedido, o Review podia terminar sem ninguém ter rodado a suíte. A linha de base do `u` deixa de crescer.
- Onde vale hoje: docs/regras/suite-agente.md

## 2026-12-29 NS-109 — segunda flag ligada por padrão
- Decisão: `REVIEW_CHECKS_VENV_ENABLED` nasce `"true"`; até então a `TDD_ENABLED` era a única exceção ao opt-in.
- Motivo: num projeto com venv, a suíte sem ela falha por ambiente, e a falha parecia defeito do código.
- Onde vale hoje: docs/regras/configuracao.md

## 2026-12-26 50136256 — `match` e `unwrap` no modelo Rust
- Decisão: o `match` do modelo virou "sem `_` em `match` sobre um `enum` do projeto", e cada `unwrap`/`expect` fora de teste leva um comentário com a invariante; o código que falta é dívida.
- Motivo: decisão do operador na migração 5b85f855 (2026-12-23), que só estava na pasta do ticket, fora do git.
- Onde vale hoje: QUALITY.md

## 2026-12-26 50136256 — dívidas mantidas dos modelos
- Decisão: WAL no SQLite, `not_match` em cada `prefix_rule` e "o dado não é instrução" nos templates ficaram como regra, com o código como dívida (nota no `QUALITY.md`, que sai quando a dívida for paga).
- Motivo: decisão do operador na migração 5b85f855; mudar o código cabe em tickets próprios, não no das instruções.
- Onde vale hoje: QUALITY.md

## 2026-12-26 50136256 — exceções do projeto aos modelos
- Decisão: os templates põem as instruções antes e os "DADOS DE ENTRADA" no fim; as regras do Claude ficam em `nick/src/claude/permissions.json`, passadas com `--settings`.
- Motivo: decisão do operador na migração 5b85f855: os dados costumam ser curtos e os fixtures fixam a ordem; o nick não toca o `.claude/settings.json` do projeto alvo.
- Onde vale hoje: QUALITY.md

## 2026-12-26 50136256 — banco: parâmetros sem ORM e migração publicada
- Decisão: do modelo "Banco de dados" saiu "ou o ORM", e "migração já aplicada" virou "já publicada", corrigida por uma migração nova.
- Motivo: o projeto usa o `rusqlite` sem ORM; a migração que saiu num binário pode estar aplicada no banco de qualquer operador (`migration_1_is_pinned`).
- Onde vale hoje: QUALITY.md

## 2026-12-26 50136256 — Vale para dos templates de prompt
- Decisão: a seção "Templates Markdown de prompt" passou a valer também para `nick/src/instructions/*.md`; o `nick/src/stacks/*.md` ficou de fora.
- Motivo: a lista da migração 5b85f855 trazia os dois, mas o `QUALITY.md` saiu sem eles; os briefs e modelos são lidos pelos agentes, e os modelos de stack não são prompts.
- Onde vale hoje: QUALITY.md

## 2026-12-26 NS-94 — indicação conferida pelo que o git versiona
- Decisão: o final de caminho deixou de ser procurado em pastas ignoradas pelo git, e o que o `.gitignore` cobre passou a valer mesmo sem existir (caminho 1 do teste manual).
- Motivo: o nick_secrets passava só porque o `nick/target/` e a `.nick/` desta máquina tinham os nomes citados, e um clone novo falhava; as 14 indicações que passavam assim foram reescritas com o ponto de partida.
- Onde vale hoje: `docs/regras/padrao-instrucoes-validacao.md`.

## 2026-12-24 NS-94 — duas exceções de linha de comando
- Decisão: a regra "o `repeticao` é a única exceção à regra 'tudo pela TUI'" saiu do `repeticao.md` e virou, no `rust.md`, a regra das duas exceções (`repeticao` e `instructions validate`).
- Motivo: a validação das instruções precisa rodar sem IA e fora da TUI; a regra mora no arquivo do `main.rs`, que despacha as duas.
- Onde vale hoje: `docs/regras/rust.md`.

## 2026-12-24 NS-94 — indicação quebrada bloqueia
- Decisão: indicação quebrada é falha (não aviso), com a busca refinada (comentários e blocos ignorados, `!`/`@`/`(`/`)`/`=` fora, achado também como final de caminho do projeto).
- Motivo: pela regra literal, o nick_secrets tinha 187 indicações quebradas; o usuário preferiu bloquear e corrigir à mão o que sobrou (citar o ponto de partida: `~/`, `<projeto>/`).
- Onde vale hoje: `docs/regras/padrao-instrucoes-validacao.md`.

## 2026-12-24 NS-94 — limite de leitura do Claude
- Decisão: o padrão trocou "o Claude Code recomenda arquivos curtos" (conferido em 2026-12-22) pelo aviso de 40 000 caracteres por arquivo, conferido em 2026-12-23.
- Motivo: a validação precisa de um número; a documentação do Claude Code dá esse aviso no `/status`.
- Onde vale hoje: `docs/regras/padrao-instrucoes-validacao.md`.

## 2026-12-23 NS-92 — A regra do TDD voltou ao AGENTS.md
- Decisão: "Siga TDD neste repositório" voltou a "Regras que valem sempre" do `AGENTS.md`.
- Motivo: ela só existia no `AGENTS.md` do piloto; ao desfazer o piloto para rodar a migração de novo, não foi para o `ABOUT.md`, e a migração não tinha como achá-la. Ao desfazer uma migração, confira cada regra dos arquivos novos contra o texto que volta.
- Onde vale hoje: `AGENTS.md`.

## 2026-12-23 NS-92 — regras saem do ABOUT.md
- Decisão: o ABOUT.md (777 KiB) foi dividido em AGENTS.md, QUALITY.md, docs/regras/ e este histórico, e apagado.
- Motivo: cada sessão carregava o arquivo inteiro; o padrão curto vale para o Claude e o Codex.
- Onde vale hoje: AGENTS.md

## 2026-12-23 NS-92 — padrão curto de instruções e histórico
- Decisão: o nick oferece o padrão AGENTS.md + QUALITY.md + docs/regras/ + .nick/HISTORY.md, com limites, conferência e registro no Concluído.
- Motivo: instruções grandes encarecem cada sessão e o Codex corta acima de 32 KiB; o piloto do siga fixou a sentinela visível e o QUALITY.md.
- Onde vale hoje: docs/regras/padrao-instrucoes.md

## 2026-12-23 NS-92 — stacks de prompt e de permissões na biblioteca
- Decisão: templates Markdown de prompt e regras de permissão dos agentes viraram stacks da biblioteca (`nick/src/stacks/`).
- Motivo: as regras gerais servem a qualquer projeto; as próprias do nick continuam nas instruções do projeto.
- Onde vale hoje: QUALITY.md

## 2026-12-23 NS-92 — `[ ]` em vez de `[[ ]]` no Bash
- Decisão: a regra "use `[ ]`, não `[[ ]]`" saiu; as linhas com `[[` ficam como estão.
- Motivo: valia para manter o estilo do `auto_scrum.sh`, que saiu no NS-75.
- Onde vale hoje: removida

## 2026-12-23 NS-92 — tabelas STRICT no SQLite
- Decisão: a regra do modelo "tabelas STRICT quando possível" não entrou no QUALITY.md.
- Motivo: reconstruir as tabelas custa mais do que rende; as colunas já têm CHECK e NOT NULL.
- Onde vale hoje: removida

## 2026-12-23 NS-92 — paginar listagens
- Decisão: a regra do modelo "pagine listagens" não entrou no QUALITY.md.
- Motivo: a TUI é um painel local que mostra as listas inteiras (projetos, tickets, agentes).
- Onde vale hoje: removida

## 2026-12-23 NS-92 — docstrings em código não modificado
- Decisão: não acrescentar nem cobrar docstring, comentário ou anotação de tipo em código que a tarefa não mudou.
- Motivo: a regra vinha do CLAUDE.md global e só estava na memória; sugerir isso no Review gera ruído.
- Onde vale hoje: QUALITY.md

## 2026-12-22 NS-106 — avaliação às cegas e resultado da repetição
- Decisão: `nick repeticao` avalia uma saída por vez no editor, com juiz opcional isolado, e sugere sem decidir.
- Motivo: comparar variantes sem saber quem gerou cada saída; a meta do NS-89 é reduzir 10% dos tokens por ticket sem piorar a qualidade.
- Onde vale hoje: docs/regras/repeticao.md

## 2026-12-22 NS-107 — leitura de outro projeto na jail
- Decisão: a tabela `project_reads` (migração 20) guarda, por máquina, quais projetos um projeto lê na jail, montados só leitura.
- Motivo: um agente às vezes precisa consultar outro projeto do mesmo módulo sem abrir a jail.
- Onde vale hoje: docs/regras/jail-ambiente.md

## 2026-12-22 NS-105 — repetição controlada
- Decisão: `nick repeticao <projeto> [<caso>]` roda casos sem interação, num repositório temporário raso, com limites de cota; é a única exceção a "tudo pela TUI".
- Motivo: uma rodada leva de minutos a horas; num terminal à parte a TUI fica livre, e a worktree apontaria para o `.git` que a jail não monta.
- Onde vale hoje: docs/regras/repeticao.md

## 2026-12-22 NS-104 — código revisado guardado quando o Review reprova
- Decisão: a última rodada reprovada vira um commit fora das branches em `refs/nick/review/<ID>/<rodada>`, sem nada sair da máquina.
- Motivo: o NS-105 precisa do estado do código no momento da reprovação para criar casos de repetição.
- Onde vale hoje: docs/regras/snapshot.md

## 2026-12-22 NS-91 — variantes por agente
- Decisão: `.nick/variants/<nome>/` define motor, modelo, esforço e templates sorteados contra o padrão, comparados por etapa e motor.
- Motivo: medir se uma variante gasta menos sem piorar a qualidade antes de adotá-la.
- Onde vale hoje: docs/regras/metricas.md

## 2026-12-22 NS-103 — qualidade e alertas locais
- Decisão: o Review grava o bloco `nick-review` no `review.md`, e o nick alerta acima de `ALERT_FACTOR` vezes a mediana do projeto.
- Motivo: acompanhar retrabalho e problemas por etapa e motor sem guardar o texto das conversas.
- Onde vale hoje: docs/regras/metricas.md

## 2026-12-21 NS-90 — consumo local por sessão e chamada
- Decisão: a coleta em segundo plano lê os arquivos de sessão dos dois motores e guarda o consumo por agente, mesmo depois de apagá-lo.
- Motivo: saber quanto cada ticket custa até a aprovação, por motor.
- Onde vale hoje: docs/regras/metricas.md

## 2026-12-21 NS-88 — papel antes do tipo em "Abrir agente"
- Decisão: o `g` abre primeiro a escolha do papel (PO, Tech Leader, Desenvolvimento, Review) e depois a do tipo.
- Motivo: a lista única de tipos ficou longa com Jira, Sentry e épico.
- Onde vale hoje: docs/regras/agentes.md

## 2026-12-18 NS-66 — plano geral do épico pelo PO
- Decisão: o tipo `po_epic_plan` cria ou revisa um plano de produto do épico em `.nick/docs/<ID do épico>/po_plan.md`.
- Motivo: um épico precisa de um plano que viva mais que um ticket.
- Onde vale hoje: docs/regras/etapas.md

## 2026-12-16 NS-87 — motores ativos e preferido
- Decisão: `engines.rs` calcula os motores ativos, o preferido e os disponíveis; sem Dev, o Review sugere o preferido.
- Motivo: um operador pode usar só um motor ou preferir o Codex.
- Onde vale hoje: docs/regras/codex.md

## 2026-12-10 NS-84 — documentação para o primeiro uso
- Decisão: o README concentra instalação, roteiro do primeiro agente, configuração e testes, com um GIF capturado do nick real.
- Motivo: quem chega precisa abrir o primeiro agente sem ler o código.
- Onde vale hoje: docs/regras/documentacao.md

## 2026-12-09 NS-85 — retomar, vincular e liberar a jail de um agente Codex
- Decisão: a retomada, o vínculo e a troca de jail do NS-57 servem aos dois motores; o vínculo usa etapa, motor e sessão escolhidos.
- Motivo: completar a onda 1 do Codex sem fluxos separados por motor.
- Onde vale hoje: docs/regras/codex.md

## 2026-12-08 NS-72 — Review sugere o motor oposto ao do Dev
- Decisão: no passo Motor, o Review sugere o motor oposto ao do último agente de Desenvolvimento do ticket.
- Motivo: um fornecedor diferente revisando o outro; o plano foi feito sobre o merge do NS-71 para reaproveitar `suggested_engine`.
- Onde vale hoje: docs/regras/etapas.md

## 2026-12-08 NS-71 — nota de complexidade e sugestão de motor
- Decisão: o Tech Leader grava `## Complexidade` com nota de 0 a 10; até 6 o Dev sugere Codex, a partir de 7 Claude.
- Motivo: usar o Codex o máximo possível sem perder qualidade; a sugestão e a escolha ficam gravadas para calibrar o limite.
- Onde vale hoje: docs/regras/etapas.md

## 2026-12-08 NS-70 — motor por agente e agentes Codex
- Decisão: cada agente tem um motor (Claude ou Codex), escolhido ao abrir e gravado no banco; o Codex roda na jail com regras próprias.
- Motivo: dividir a cota entre dois fornecedores; o spike NS-69 deu "seguir" e a prova real derrubou o `approval_policy="untrusted"`.
- Onde vale hoje: docs/regras/codex.md

## 2026-12-07 NS-83 — fim do bash em execução
- Decisão: o binário não executa mais bash em uso real; A1: `EDITOR` com argumentos roda por `sh`; A2: a ferramenta de paridade saiu.
- Motivo: A3: a guarda de referências mortas vale para documentos e código de produção, não para comentários de histórico nem testes.
- Onde vale hoje: docs/regras/rust.md

## 2026-12-07 NS-82 — o init e o fim da `lib/config`
- Decisão: a árvore `.nick/`, o `.gitignore` dela e o esqueleto do `nick.conf` passaram para o Rust; a fonte única das chaves é `config::NICK_KEYS`.
- Motivo: sexta fatia do NS-76; tudo passa pela TUI, sem linha de comando.
- Onde vale hoje: docs/regras/configuracao.md

## 2026-12-07 NS-81 — o launcher
- Decisão: o `bin/nick-agent` virou `nick/src/launcher/`, chamado em processo; o PTY executa o argv direto, sem bash; o log do prompt usa a hora local.
- Motivo: quinta fatia do NS-76; a ponte inteira saiu. A hora local no nome do log é de propósito: o operador procura o log pela hora que vê.
- Onde vale hoje: docs/regras/launcher.md

## 2026-12-07 NS-80 — a jail em Rust
- Decisão: a `lib/jail/` virou `nick/src/jail/`, com o argv do `ai-jail` idêntico nos casos reais e o `allow_hosts.txt` lido a cada abertura.
- Motivo: quarta fatia do NS-76, a mais sensível; a lista de hosts muda sem recompilar.
- Onde vale hoje: docs/regras/jail.md

## 2026-12-06 NS-79 — regras e conversas do `claude` em Rust
- Decisão: a `lib/claude/` virou `nick/src/claude/`; o `permissions.json` vai embutido no binário (`include_str!`).
- Motivo: terceira fatia do NS-76; arquivo ausente ou vazio quebra a compilação, em vez de falhar em execução.
- Onde vale hoje: docs/regras/claude.md

## 2026-12-06 NS-78 — renderização do prompt em Rust
- Decisão: o `prompt.sh` com `envsubst` virou `nick/src/prompt.rs`; os templates vão embutidos e os blocos de prompt só existem no `prompt.rs`.
- Motivo: segunda fatia do NS-76, provada byte a byte contra os fixtures do bash.
- Onde vale hoje: docs/regras/prompts.md

## 2026-12-06 NS-77 — leitura do `nick.conf` em Rust
- Decisão: o leitor do `.nick/nick.conf` e a checagem do `.nick.conf` antigo passaram para `nick/src/config.rs`, com uma ponte temporária.
- Motivo: primeira fatia do NS-76, com os testes em bash como gabarito de paridade.
- Onde vale hoje: docs/regras/configuracao-leitor.md

## 2026-12-06 NS-59 — tabela única de teclas
- Decisão: tecla e texto da ajuda saem de uma tabela só (`bindings::BINDINGS`); um teste confere cada tecla que um texto cita.
- Motivo: antes o `app.rs` tratava a tecla e o `ui.rs` escrevia a ajuda à parte, sem nada ligando as duas pontas.
- Onde vale hoje: docs/regras/tui.md

## 2026-12-06 NS-75 — remoção do `auto_scrum.sh` e do protótipo
- Decisão: saíram o `auto_scrum/auto_scrum.sh`, a suíte dele, `auto_scrum/logs/` e o `prototype/panel/`; o nick é o único caminho.
- Motivo: a TUI cobria tudo o que o script fazia; manter dois caminhos dobrava a manutenção.
- Onde vale hoje: removida

## 2026-12-04 NS-76 — épico bash → Rust
- Decisão: todo o bash que o nick executa foi para o Rust (fatias R1–R7 = NS-77..NS-83), sem mudar comportamento.
- Motivo: uma linguagem só, sem `envsubst`/`bash`, e base para o motor Codex sem `case "$MOTOR"` em bash.
- Onde vale hoje: docs/regras/rust.md

## 2026-12-04 NS-65 — Codex no painel, onda 1
- Decisão: o Codex entra como segundo motor só no painel; não se troca o motor no meio de uma etapa; o spike de jail e regras é o portão.
- Motivo: dividir a cota entre dois fornecedores e ter um revisando o outro; a onda 2 (modelo local) ficou para depois.
- Onde vale hoje: docs/regras/codex.md

## 2026-12-04 NS-74 — licença GPL-3.0-only e checagem das dependências
- Decisão: o nick é GPL-3.0-only, e o `make test` roda `cargo deny check licenses` com uma lista conferida à mão.
- Motivo: toda versão fica aberta; o `-only` não aceita de antemão uma GPL futura; a AGPL não protegeria um programa local.
- Onde vale hoje: docs/regras/dependencias.md

## 2026-12-04 NS-73 — ícones de módulo e projeto na árvore
- Decisão: a linha do módulo mostra `◆`, a do projeto `■`, com o nome em negrito.
- Motivo: os dois primeiros níveis se distinguiam só pelo recuo.
- Onde vale hoje: docs/regras/tui-arvore.md

## 2026-12-04 NS-68 — apagar um agente
- Decisão: `Delete` num agente apaga a linha do banco só do nick, com confirmação; a conversa do motor fica.
- Motivo: um agente que começou errado ficava para sempre no ticket.
- Onde vale hoje: docs/regras/agentes.md

## 2026-12-03 NS-67 — colagem nos formulários e campos longos no editor
- Decisão: o bracketed paste fica ligado em toda a TUI; colagem com quebra de linha num campo de uma linha vai para o editor.
- Motivo: fora do terminal do agente, uma colagem virava teclas: o Enter confirmava o formulário e o resto caía na árvore como atalho.
- Onde vale hoje: docs/regras/tui.md

## 2026-12-03 NS-64 — ordem da árvore
- Decisão: os filhos de cada nó abaixo do projeto seguem uma ordem fixa (ID natural, com `NS-9` antes de `NS-10`), não a do banco.
- Motivo: a ordem de criação deixava a árvore imprevisível.
- Onde vale hoje: docs/regras/tui-arvore.md

## 2026-12-03 NS-63 — título no cabeçalho do agente
- Decisão: o cabeçalho do agente mostra `<projeto> · <Etapa> · <ID> · <título> · <jail>`.
- Motivo: com vários agentes, o ID sozinho não dizia do que se tratava.
- Onde vale hoje: docs/regras/agentes.md

## 2026-12-03 NS-62 — vincular sessão existente
- Decisão: o operador vincula a um ticket ou épico uma conversa aberta à mão no mesmo projeto; o nick valida e abre pela retomada.
- Motivo: trabalho começado fora do nick ficava sem lugar na árvore.
- Onde vale hoje: docs/regras/agentes.md

## 2026-11-26 NS-56 — Shift+clique na ajuda do terminal
- Decisão: a ajuda do terminal do agente ensina Shift+clique e Shift+arrasto para copiar e colar com a captura do mouse ligada.
- Motivo: com a captura ligada, o terminal de fora entrega o clique direito e o arrasto ao nick.
- Onde vale hoje: docs/regras/tui.md

## 2026-11-26 NS-57 — liberar e prender a jail de um agente
- Decisão: `l` troca a jail só desse agente e só até ele fechar, com confirmação; liberar é fechar e retomar na mesma conversa.
- Motivo: às vezes um agente precisa de algo fora da jail sem desligá-la para o projeto inteiro.
- Onde vale hoje: docs/regras/jail.md

## 2026-11-24 NS-61 — etapa Rejeitado
- Decisão: a etapa Rejeitado, escolhida no `m` a partir de qualquer etapa, exige motivo e bloqueia agentes.
- Motivo: um ticket que não ia ser feito só podia ir para Concluído.
- Onde vale hoje: docs/regras/etapas.md

## 2026-11-24 NS-55 — letreiro do nó selecionado na árvore
- Decisão: linha não selecionada que não cabe termina em `…`; a selecionada rola como letreiro, em ciclo.
- Motivo: o `List` do ratatui cortava o nome na borda sem indicação.
- Onde vale hoje: docs/regras/tui-arvore.md

## 2026-11-23 NS-54 — concluir épicos e filtro de concluídos
- Decisão: um épico concluído tem todos os tickets concluídos, com reabertura automática; os filtros `f` e `d` são lembrados.
- Motivo: o épico do NS-40 não tinha fim.
- Onde vale hoje: docs/regras/tui-arvore.md

## 2026-11-22 NS-53 — link do Jira montado pelo ID
- Decisão: a chave `JIRA_URL` guarda a base dos links; o painel mostra `Jira: <base><ID>` e os formulários do Jira já abrem preenchidos.
- Motivo: o operador colava o link à mão a cada agente.
- Onde vale hoje: docs/regras/configuracao.md

## 2026-11-22 NS-52 — instalador local
- Decisão: `make install`/`make uninstall` instalam num prefixo (padrão `~/.local`, sem sudo); o uninstall remove só o que o manifesto lista.
- Motivo: o nick instalado precisava rodar sem o checkout.
- Onde vale hoje: docs/regras/instalador.md

## 2026-11-22 NS-46 — borda de foco nos diálogos
- Decisão: o foco é de quem recebe as teclas, incluindo os diálogos (`ui::focused`: diálogo, terminal, lista).
- Motivo: com um diálogo aberto, a lista continuava com a borda grossa.
- Onde vale hoje: docs/regras/tui.md

## 2026-11-21 NS-45 — etapa Aberto, cores e avanço ao abrir agente
- Decisão: a etapa Aberto vem antes de PO, as etapas têm cores, e abrir um agente de etapa posterior avança o ticket.
- Motivo: o ticket recém-criado não tinha etapa própria, e o operador esquecia de mudar a etapa à mão.
- Onde vale hoje: docs/regras/etapas.md

## 2026-11-21 NS-51 — a gata Nick no painel
- Decisão: a gata do operador aparece em pixel art na base da coluna da esquerda, sempre visível, sumindo só por falta de espaço.
- Motivo: identidade do nick; decisão do analista, sem opção de desligar.
- Onde vale hoje: docs/regras/tui-arvore.md

## 2026-11-21 NS-50 — retomada segue a troca de sessão do claude
- Decisão: a retomada segue a cadeia de sessões que o `claude` registra no arquivo da sessão antiga.
- Motivo: o `claude` pode continuar a conversa noutra sessão, e a retomada abria a antiga.
- Onde vale hoje: docs/regras/claude.md

## 2026-11-21 NS-49 — Shift+Enter no terminal do agente
- Decisão: o nick pede ao terminal de fora o modo de teclado que distingue o Shift+Enter e o repassa ao agente.
- Motivo: no Konsole, o Shift+Enter enviava a mensagem incompleta dentro do nick.
- Onde vale hoje: docs/regras/tui.md

## 2026-11-21 NS-44 — Ctrl+Z descartado no terminal do agente
- Decisão: com o foco no terminal do agente, o nick descarta o Ctrl+Z sem escrever nada no PTY.
- Motivo: o `claude` se suspendia e o painel do agente travava até encerrá-lo.
- Onde vale hoje: docs/regras/tui.md

## 2026-11-21 NS-43 — atalhos de letra sem diferença de maiúscula
- Decisão: atalho de letra não diferencia maiúscula de minúscula.
- Motivo: com Caps Lock ou Shift, a maioria dos atalhos não fazia nada.
- Onde vale hoje: docs/regras/tui.md

## 2026-11-21 NS-41 — instrução de não contornar uma recusa
- Decisão: o prompt de sistema manda o agente parar e perguntar quando uma regra recusa um comando, em vez de contorná-lo.
- Motivo: um agente recusado tentava o mesmo efeito por outro caminho (`sh -c`, script).
- Onde vale hoje: docs/regras/claude.md

## 2026-11-21 NS-47 — cópia de sabotagem sem apagar nada
- Decisão: a regra da sabotagem não manda apagar a cópia; o agente confere com `git status --short --ignored` e informa o caminho.
- Motivo: com a instrução do NS-41, o agente parava e perguntava em toda validação com `rm -rf` (recusado pelo deny).
- Onde vale hoje: AGENTS.md

## 2026-11-21 NS-40 — épicos opcionais
- Decisão: o épico é um nível opcional entre projeto e ticket, para planos que vivem mais que um ticket.
- Motivo: conversas longas (como o plano da migração da TUI) não cabiam num ticket.
- Onde vale hoje: docs/regras/tui-arvore.md

## 2026-11-20 NS-39 — retomar e arquivar agentes
- Decisão: um agente que terminou fica parado e pode ser retomado na mesma conversa ou arquivado.
- Motivo: um agente cujo `claude` terminou, ou cujo nick fechou, era uma conversa perdida.
- Onde vale hoje: docs/regras/agentes.md

## 2026-11-20 NS-38 — navegação em árvore
- Decisão: as telas em sequência deram lugar a uma árvore expansível à esquerda e a um painel contextual à direita.
- Motivo: com vários níveis (módulo, projeto, épico, ticket, agente), as telas em sequência escondiam o contexto.
- Onde vale hoje: docs/regras/tui-arvore.md

## 2026-11-20 NS-37 — foco evidente no painel
- Decisão: o painel com o foco tem borda grossa e colorida; o outro, borda simples.
- Motivo: o operador mandava sem querer uma tecla para o agente quando queria navegar na lista.
- Onde vale hoje: docs/regras/tui.md

## 2026-11-20 NS-36 — etapa do ticket, histórico e edição do ID
- Decisão: o ticket tem etapa atual com histórico, e "Editar ID" renomeia `.nick/docs/<ID>/`.
- Motivo: acompanhar em que ponto do fluxo cada ticket está e corrigir um ID provisório.
- Onde vale hoje: docs/regras/etapas.md

## 2026-11-19 NS-35 — etapas do auto_scrum na casca
- Decisão: o `g` passou a seguir o fluxo do `auto_scrum.sh` (tipos, perguntas, prompt, confirmação e argv).
- Motivo: levar o fluxo do script para a TUI sem mudar o prompt que o agente recebe.
- Onde vale hoje: docs/regras/agentes.md

## 2026-11-19 NS-34 — vários agentes na casca
- Decisão: vários agentes ficam vivos ao mesmo tempo, cada um no seu PTY, sem limite, ao lado da lista.
- Motivo: fechar o P1 do épico NS-28 (processos simultâneos difíceis de manusear).
- Onde vale hoje: docs/regras/agentes.md

## 2026-11-19 NS-33 — agentes na casca
- Decisão: o `g` num ticket abre o agente num terminal embutido; o estado do agente fica no banco e a limpeza roda ao abrir o nick.
- Motivo: fatia F3a do épico NS-28; um agente órfão de um nick que morreu precisava ser reconhecido.
- Onde vale hoje: docs/regras/agentes.md

## 2026-11-18 NS-32 — tickets na casca
- Decisão: a navegação ganhou o nível Tickets; o esquema entrou na migração 2, ligado ao projeto com `ON DELETE CASCADE`.
- Motivo: fatia F2b do épico NS-28; as regras sem tela ficam em `tickets.rs`, no molde do `projects.rs`.
- Onde vale hoje: docs/regras/banco.md

## 2026-11-18 NS-31 — a casca `nick`
- Decisão: o crate `nick/` é a TUI em Rust (ratatui, crossterm, rusqlite `bundled`) com banco no state dir do XDG e cadastro explícito de projetos.
- Motivo: fatia F2a do épico NS-28; o cadastro automático pelo cwd do plano foi descartado.
- Onde vale hoje: docs/regras/rust.md

## 2026-11-17 NS-29 — protótipo do painel
- Decisão: o `prototype/panel/` foi um protótipo descartável para provar o painel com o `claude` real na jail.
- Motivo: responder se o painel era usável antes de escrever a casca; saiu no NS-75.
- Onde vale hoje: removida

## 2026-11-17 sem-ticket — configuração só em `.nick/nick.conf`
- Decisão: a configuração do projeto é só o `.nick/nick.conf` do projeto; o `.nick.conf` na raiz e os `projects/*.conf` saíram.
- Motivo: um lugar só por projeto, versionável e junto da pasta `.nick/`.
- Onde vale hoje: docs/regras/configuracao.md

## 2026-11-12 sem-ticket — tickets no Jira NS
- Decisão: os tickets saíram do Taiga para o Jira, projeto NS, com a numeração preservada (NS-N = Taiga #N).
- Motivo: o Taiga não tinha MCP; no Jira o agente lê e atualiza os tickets direto.
- Onde vale hoje: AGENTS.md

## 2026-11-11 sem-ticket — `make test` e `tests/run_all.sh`
- Decisão: um runner único acha as suítes pelo nome e pelo lugar, e o `make test` só o chama.
- Motivo: suíte nova entra sem mexer no runner nem no Makefile.
- Onde vale hoje: docs/regras/testes.md

## 2026-11-03 sem-ticket — reaproveitar antes de criar
- Decisão: Tech Leader, Dev e Review procuram o que já existe antes de criar; o existente que quase serve é adaptado dentro do escopo.
- Motivo: evitar código paralelo ao que já resolve o problema.
- Onde vale hoje: QUALITY.md

## 2026-11-02 sem-ticket — regras de deny/ask do Claude Code
- Decisão: regras de deny e ask passadas pelo nick com `claude --settings`, sempre ativas, sem tocar nos settings do projeto nem do usuário.
- Motivo: o Desenvolvimento roda em `--permission-mode auto` e não tinha nenhuma negação.
- Onde vale hoje: docs/regras/claude.md

## 2026-11-02 sem-ticket — pasta `.nick/` no projeto alvo
- Decisão: tudo o que o nick grava no projeto alvo fica em `.nick/` (configuração, troca e docs), com `.gitignore` próprio.
- Motivo: não espalhar arquivos do nick pelo projeto do cliente.
- Onde vale hoje: docs/regras/configuracao.md

## 2026-11-01 NS-13 — sandbox do agente com ai-jail
- Decisão: integrar o ai-jail existente, opt-in por projeto com `JAIL_ENABLED` (padrão false), sem fallback quando faltam requisitos.
- Motivo: o Desenvolvimento roda em modo auto; a jail limita escrita e rede além das regras de deny.
- Onde vale hoje: docs/regras/jail.md

## 2026-10-31 sem-ticket — metodologia TDD por projeto
- Decisão: `TDD_ENABLED` (ligada por padrão) monta os blocos de TDD de Tech Leader, Dev e Review.
- Motivo: nem todo projeto tem suíte de testes; os critérios precisam dizer como serão verificados.
- Onde vale hoje: docs/regras/prompts.md

## 2026-10-31 sem-ticket — código compartilhado em `lib/` e registro de chaves
- Decisão: código bash comum às ferramentas ficava em `lib/<assunto>/`, e as chaves num registro único.
- Motivo: evitar cópias entre o script e o launcher; a `lib/` sumiu no NS-83 e o registro virou `config::NICK_KEYS`.
- Onde vale hoje: docs/regras/configuracao.md

## 2026-09-17 sem-ticket — validação da configuração
- Decisão: chave ausente vale o padrão, com aviso; valor inválido é erro que impede abrir o agente.
- Motivo: uma configuração antiga continua funcionando, e um erro de digitação não passa em silêncio.
- Onde vale hoje: docs/regras/configuracao-leitor.md

## 2026-09-17 sem-ticket — menus com opção "Sair (q)"
- Decisão: todo menu do `auto_scrum.sh` passava pelo `select_menu`, que acrescentava "Sair (q)".
- Motivo: um menu novo ganhava a saída só por usar o helper; na TUI, `q` sai só nas listas.
- Onde vale hoje: docs/regras/tui.md

## 2026-09-17 sem-ticket — sabotagem zerou o `.nick.conf` real
- Decisão: sabotagem só numa cópia fora do repositório, com o `cd` na cópia no mesmo comando que roda a suíte.
- Motivo: uma sabotagem rodada da raiz (o cwd volta para a raiz) zerou o `.nick.conf` real do projeto.
- Onde vale hoje: AGENTS.md

## 2026-09-16 sem-ticket — análise de impacto em produção no PO
- Decisão: `PRODUCTION_ENABLED` monta no PO o bloco de análise de impacto em produção.
- Motivo: projetos com produção precisam avaliar risco já no ticket.
- Onde vale hoje: docs/regras/prompts.md

## 2026-09-12 sem-ticket — README genérico
- Decisão: o README descreve uso e comportamento estável, sem repetir detalhe que muda com o código.
- Motivo: detalhe repetido ficava desatualizado a cada ticket.
- Onde vale hoje: docs/regras/documentacao.md

## 2026-08-17 sem-ticket — Tech Leader a partir do Jira e DRY entre templates
- Decisão: `tech_leader_jira` busca o ticket pelo MCP; o texto comum a templates do mesmo papel vira um bloco compartilhado.
- Motivo: os pontos de entrada do mesmo papel não podem divergir no critério nem no formato.
- Onde vale hoje: docs/regras/prompts.md

## 2026-08-14 sem-ticket — PO conversar e PO a partir do Jira
- Decisão: `po_discussion` começa só com um assunto e conversa antes; `po_jira` busca o ticket existente pelo MCP.
- Motivo: nem todo ticket nasce pronto; um ticket que já existe não deve ser redigitado.
- Onde vale hoje: docs/regras/etapas.md

## 2026-08-03 sem-ticket — cwd no projeto alvo e Sentry no PO
- Decisão: o agente roda com o cwd no projeto alvo (os MCP vêm do `.mcp.json` dele); só o PO acessa o Sentry.
- Motivo: o agente lê o código e os MCP do projeto certo sem receber caminho.
- Onde vale hoje: docs/regras/etapas.md

## 2026-07-29 sem-ticket — plano, flags e modo auto
- Decisão: o Tech Leader grava o plano num caminho fixo lido por Dev e Review; flags booleanas por projeto; `--permission-mode auto` só no Desenvolvimento.
- Motivo: Dev e Review acham o plano sem perguntar; o Desenvolvimento escreve código e as outras etapas confirmam cada ação.
- Onde vale hoje: docs/regras/etapas.md

## 2026-07-29 sem-ticket — idioma do código e qualidade bash
- Decisão: código em inglês, PT-BR só no que o usuário vê; regras de bash (set -euo pipefail, aspas, local, shellcheck).
- Motivo: identificadores são estrutura lida por quem mexe no código; as regras evitam as três classes de bug mais comuns em bash.
- Onde vale hoje: QUALITY.md

## 2026-07-26 sem-ticket — idioma dos prompts
- Decisão: os templates de prompt ficam em PT-BR, instruções e dados.
- Motivo: o ganho do inglês é pequeno nessas tarefas, e quem edita os templates é o usuário.
- Onde vale hoje: docs/regras/prompts.md

## 2026-07-25 sem-ticket — auto_scrum v1 sem encadeamento entre etapas
- Decisão: cada etapa (PO, Tech Leader, Dev, Review) roda à parte; o humano decide quando voltar ao Dev depois do Review.
- Motivo: decisão do usuário; não implementar encadeamento automático sem pedido explícito.
- Onde vale hoje: docs/regras/etapas.md

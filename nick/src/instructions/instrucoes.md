# Padrão das instruções do projeto

Vale para qualquer arquivo de instruções lido pelo Claude ou pelo Codex. Siga-o ao criar,
mudar, mover ou remover uma regra.

## O que entra em cada lugar

- `AGENTS.md` (raiz): só as regras que valem em **toda** tarefa (idioma, commit, permissões,
  qualidade, testes) e um **índice** de `docs/regras/*.md`, uma linha por arquivo: "ao mexer
  em X, leia `docs/regras/x.md`". Sem histórico, sem "por quê" longo, sem exemplos longos.
- `docs/regras/<assunto>.md`: as regras de um assunto, curtas e no imperativo. Um assunto por
  arquivo; o nome do arquivo é o assunto. É lido só quando a tarefa toca no assunto.
- `.nick/HISTORY.md` (versionado): um registro por decisão antiga, no formato abaixo. Não é
  regra vigente.
- `CLAUDE.md`: se existir, contém **só** a linha `@AGENTS.md`. Motivo: o Claude Code lê o
  `AGENTS.md` sozinho só quando não há `CLAUDE.md` (e só a partir da versão 2.1.277);
  versões antigas precisam do import; um `CLAUDE.md` com regras próprias faz cada motor
  seguir regras diferentes.
- `ABOUT.md` (ou equivalente): não guarda regras; é removido ou vira uma apresentação curta.

## Cada regra em um único lugar

Uma regra fica em um só arquivo. Ao mover uma regra, apague a origem.

## Limites de tamanho

- Carregado em toda sessão (`AGENTS.md` + `CLAUDE.md` da raiz): no máximo **16 KiB (16 384
  bytes)**, a metade do menor limite de leitura dos dois motores. O Codex lê no máximo 32 KiB
  das instruções do projeto (`project_doc_max_bytes`, padrão); o Claude Code recomenda
  arquivos curtos. Conferido na documentação oficial em 2026-12-22.
- Cada `docs/regras/*.md`: no máximo **8 KiB** (aviso; não é lido em toda sessão).
- Cada registro do histórico: no máximo **6 linhas**.
- `ABOUT.md`, se existir: no máximo **4 KiB**.

## Regra de vencimento

- Uma regra que mudou é **substituída** no lugar, sem acumular "mudou no ticket X"; a decisão
  antiga vira um registro no histórico.
- Uma regra que não vale mais é removida do `AGENTS.md` ou de `docs/regras/` e vira um
  registro no histórico.
- Nunca "registre tudo": registre só a decisão que explica uma regra de hoje ou evita repetir
  um erro.

## Formato do histórico

Em `.nick/HISTORY.md`, o mais novo no topo:

```
## <AAAA-MM-DD> <ID-do-ticket> — <assunto curto>
- Decisão: <uma linha>
- Motivo: <uma ou duas linhas>
- Onde vale hoje: <docs/regras/x.md | AGENTS.md | removida>
```

## Como consultar o histórico

Consulte `.nick/HISTORY.md` só em caso de dúvida sobre o motivo de uma regra ou decisão
antiga; busque pelo ID do ticket ou pelo assunto (ex: `grep -n -A5 'NS-41' .nick/HISTORY.md`)
e leia só o trecho. Nunca carregue o arquivo inteiro.

## Arquivos globais

`~/.claude/CLAUDE.md` e `~/.codex/AGENTS.md` seguem as mesmas regras e limites, mas **só
mudam com autorização explícita do usuário**, em pedido separado. Nem o nick nem um ticket de
projeto os alteram.

## Como migrar

Vale para o ticket de migração e para as limpezas seguintes:

1. Inventarie cada regra do texto antigo (`CLAUDE.md`, `ABOUT.md` ou equivalente).
2. Classifique cada uma em: *mantida no AGENTS.md*, *movida para docs/regras/x.md*, *virou
   registro no histórico* ou *removida* (com o motivo).
3. Grave essa lista em `.nick/docs/<ID>/regras-revisao.md` e espere o operador aprovar
   **antes** de apagar o texto antigo.
4. Aplique a lista: crie o `AGENTS.md`, os `docs/regras/*.md` e os registros; deixe o
   `CLAUDE.md` só com `@AGENTS.md`; remova o texto antigo.
5. Confira os limites acima e faça a prova de sessão real: com a última linha do `AGENTS.md`
   sendo `<!-- fim das instruções: <ID> -->`, abra uma sessão de cada motor e peça, sem ler
   arquivos, a última linha das instruções do projeto; a resposta precisa trazer essa linha.

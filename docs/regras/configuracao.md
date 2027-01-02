# Configuração do projeto e pasta `.nick/`

Vale para `nick/src/config.rs`, `docs.rs`, `paths.rs`, `projects.rs` e para o que o nick grava no
projeto alvo. A leitura e os avisos do `nick.conf` estão em `docs/regras/configuracao-leitor.md`.

## Pasta `.nick/` no projeto alvo

- Tudo o que o nick guarda no projeto alvo fica em `.nick/`, na raiz do projeto:

```
.nick/
├── .gitignore        # exatamente: *  !.gitignore  !nick.conf  !HISTORY.md   (versionado)
├── nick.conf         # configuração do projeto (versionada)
├── HISTORY.md        # histórico das instruções (versionado)
├── troca/            # troca de arquivos com o usuário (ignorada)
├── uso/              # cota das sessões (ignorada)
└── docs/
    └── <ID>/         # plan.md, review.md, prints de validação (ignorada por padrão)
```

- Os nomes são constantes (`docs::NICK_DIR_NAME`, `DOCS_DIR_NAME`, `EXCHANGE_DIR_NAME`,
  `config::CWD_FILE_NAME`); a linha `!nick.conf` do `.gitignore` sai da constante do nome do
  arquivo, nunca de um texto à parte.
- `docs::prepare_nick_dir` monta a árvore, menos o `nick.conf` e as pastas `docs/<ID>/` (o
  agente as cria ao gravar). Ele só grava o `.gitignore` se ele não existir: um `.gitignore`
  existente, editado ou não, nunca é sobrescrito; `.nick/troca/` e `.nick/docs/` existentes
  ficam como estão. Não cria `.gitignore` em `.nick/troca/` nem em `.nick/docs/`.
- Se não der para criar a árvore, a mensagem é a de erro da estrutura `.nick/`, sem o erro cru
  do sistema, e nada segue (o prompt promete a pasta).
- Ninguém pré-cria `.nick/docs/<ID>/`: quem grava é o agente. A exceção é o ticket marcado das
  instruções (migração ou limpeza): na criação, o nick grava `.nick/docs/<ID>/validacao-antes.txt`;
  ao abrir o Tech Leader, o padrão (`.nick/docs/<ID>/instrucoes.md`) e os modelos
  (`.nick/docs/<ID>/qualidade.md`), sempre por cima; no Concluído aprovado,
  `.nick/docs/<ID>/validacao-depois.txt`. Os logs da suíte antes do Review também são do nick
  (`.nick/docs/<ID>/suite/`, `suite.md`); os da suíte que o agente roda, em `suite-agente/`, são
  do agente.
- Para versionar os docs (decisão do time do projeto alvo), acrescenta-se `!docs/` e
  `!docs/**` ao `.nick/.gitignore`. Quem não quer versionar o `.nick/` põe `.nick/` no
  `.git/info/exclude` do repositório dele.
- Os testes com git real rodam isolados da configuração global
  (`GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1`): um `core.excludesFile` global que
  ignore `.nick/` faria esses testes passarem ou falharem à toa. O teste do `.gitignore` deste
  repositório confere com `check-ignore -v` que a regra vem do `.gitignore` da raiz.
- A troca de arquivos (`.nick/troca/`) é a seção que fecha o prompt de toda etapa
  (`prompt::exchange_block`): ela recebe o que o agente entrega, "menos o que o prompt mandar
  gravar em outro lugar (ex: os prints de validação de um ticket)", e diz que o `.gitignore` é
  o de `.nick/`. Fica dentro do projeto porque, com a jail, só o projeto é visível e gravável;
  por isso o bloco vai no prompt sempre, e não no aviso da jail.

## O `nick.conf`

- A configuração de cada projeto mora só em `.nick/nick.conf`, na raiz do projeto alvo. A busca
  é só nessa pasta, sem subir para diretórios pais nem para a raiz do git.
- Sem `.nick/nick.conf`, o launcher para com `Erro: não há configuração do projeto em
  <arquivo>. Crie-a pelo nick, na configuração do projeto.`, sem criar nada.
- A configuração é criada, editada e atualizada pelo formulário da TUI (tecla `c` no projeto ou
  botão "Criar configuração"), nunca sobrescrita na criação (`docs::create_config`).
- O nome fica dentro de uma pasta oculta, sem `*.sh`, sem shebang, sem `.env` e sem
  `*.yml`/`*.json`/`*.toml`/`*.ini`, para não ser apanhado pelo lint, pre-commit ou CI do time
  alvo. O esqueleto sai sem espaço no fim de linha, com LF e terminando em `\n` (coberto por
  teste).
- O valor de `STACK_DESCRIPTION` entra literal no prompt, inclusive no Desenvolvimento em modo
  auto: o leitor protege o shell, não o prompt. Mudanças num `.nick/nick.conf` passam pelo
  mesmo review de PR que as instruções do projeto; o `REVIEW_CHECKS` mais que as outras, porque
  o nick executa os comandos dele (sem a jail, como o usuário).
- O `<projeto>/.nick.conf` antigo nunca é lido, movido nem apagado (`config::legacy_check`): só
  ele existe → erro com o comando de migração (`mkdir -p .nick && mv .nick.conf
  .nick/nick.conf`); os dois existem → vale o novo, com aviso de que o antigo é ignorado.

## Registro de chaves

- O registro das chaves é só o `config::NICK_KEYS`. Uma chave nova entra só nele, com nome,
  padrão, nota, comentário (`comment`, o texto acima da chave no esqueleto) e rótulo (`label`, o
  do campo do formulário); o esqueleto (`config::skeleton`), o formulário e os avisos saem dele.
- Testes sobre o `NICK_KEYS` cobram: nome em `^[A-Z][A-Z0-9_]*$` sem repetir, padrões,
  comentário não vazio e sem espaço, tab ou `\r` no fim de linha, rótulo em toda chave.
- Liga/desliga é a chave com nome terminado em `_ENABLED` (`config::is_toggle`). Uma flag nova
  termina em `_ENABLED` e entra com padrão `"false"` (opt-in); uma chave de texto entra com
  `""`. As exceções, com `"true"`, são `TDD_ENABLED` e `REVIEW_CHECKS_VENV_ENABLED`: uma flag nova
  só as copia se desligar por padrão removesse um comportamento que todo projeto já tinha, ou se
  o desligado fosse quase sempre um erro (a suíte de um projeto com venv, sem ela, falha).
- A nota da chave existe só quando o texto genérico enganaria (hoje `PRODUCTION_ENABLED`,
  `TDD_ENABLED`, `REVIEW_CHECKS_VENV_ENABLED`, `ALERT_FACTOR`, `ALERT_MIN_TICKETS`,
  `INSTRUCTIONS_CLEANUP_DAYS`, `INSTRUCTIONS_CLEANUP_GROWTH`, `REVIEW_CHECKS_TIMEOUT` e
  `CONTEXT_LIMIT`). Nas de
  número, a nota começa com "vazio usa o padrão N:", e um teste confere que N é o padrão que o
  código usa.
- Um projeto com `nick.conf` sem a chave nova fica em vermelho na árvore
  (`· atualizar configuração`) e no painel, e a tecla `c` acrescenta as que faltam.

## Modelo e esforço por etapa

- `STAGE_MODELS` e `STAGE_EFFORTS` usam `etapa:motor=valor` separado por `;`. Ignore espaços
  ao redor e entradas vazias. Corte no primeiro `=`. A etapa e o motor são exatos.
- `stage_models::parse` recusa par repetido, formato, UTF-8 ou valor inválido e controles.
  Use a validação de modelo e esforço das variantes. Mostre chave, entrada segura e como
  corrigir. Valide ambas as chaves ao salvar e antes de abrir, vincular ou retomar qualquer
  agente, antes de gravar ou tomar a trava. A precedência está em `metricas.md`.

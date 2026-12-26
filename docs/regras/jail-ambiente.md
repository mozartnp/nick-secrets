# Jail (ai-jail): home, clipboard e aviso ao agente

Vale para `nick/src/jail/` (`toolchain_dirs`, `playwright_browsers`, `status_line`,
`landlock_state`, `agent_notice`, `read_mounts`) e para a chave `JAIL_CLIPBOARD`.

## Home da jail

- Toolchains do home: lista fixa no nick, somente leitura (`jail::toolchain_dirs`): dos diretórios
  `~/.pyenv`, `~/.nvm`, `~/.rbenv`, `~/.asdf`, `~/.local/share/mise`, `~/.local/share/uv/python`,
  `~/.sdkman` e `~/.volta`, os que existem, cada um num `--map`. Só gerenciadores de versão: nunca
  diretório de configuração ou credencial. Do uv, só os interpretadores, nunca o `~/.local/share/uv`
  inteiro (lá ficam credenciais de índice em texto puro). Um gerenciador novo entra editando a
  lista, o teste e o README. Os testes usam um home falso por caso.
- Não use `--no-private-home` (expõe o home quase inteiro, com escrita), nem uma chave de
  `ro_maps` no `.nick/nick.conf`.
- Navegadores do Playwright (`jail::playwright_browsers`): o diretório é o
  `PLAYWRIGHT_BROWSERS_PATH` do ambiente, se definido, senão `~/.cache/ms-playwright`; nada se
  não for diretório, se não for absoluto (`"0"` ou relativo) ou se tiver `:` (quebraria o
  `--map ORIGEM:DESTINO`). Vai em `--map <origem>:~/.ms-playwright` e `--env
  PLAYWRIGHT_BROWSERS_PATH=~/.ms-playwright`, nunca no mesmo caminho: o ai-jail descarta o
  `~/.cache` gravável dele quando um mapa somente leitura cai dentro dele. O sandbox do Chromium
  não funciona na jail; o Playwright lança com `--no-sandbox`.
- O `--toolchains` monta, graváveis, caches do próprio ai-jail (vistos como `~/.cache`,
  `~/.npm`, `~/.cargo/registry`, `~/.cargo/git`), que persistem entre projetos e sessões (risco
  aceito: um pacote adulterado num projeto pode ser instalado noutro); o README diz como zerar.

## Clipboard e linha de status

- `JAIL_CLIPBOARD` (chave de texto, três níveis cumulativos): `"restrito"` não acrescenta nada
  (não copia; cola-se pelo botão direito → Colar); `"medio"` (e vazio, o padrão) acrescenta
  `--terminal-passthrough` (copia; o agente pode escrever no clipboard e mandar sequências de
  controle ao terminal); `"brando"` acrescenta `--terminal-passthrough --display` (o Ctrl+V cola;
  o agente pode ler o clipboard, abrir janelas e, em alguns compositores, digitar noutras).
- Só `jail::check`, com a jail ligada, valida o nível: outro valor (inclusive `"MEDIO"` ou com
  espaço) para com o valor, o arquivo e os valores aceitos, sem a lista de requisitos. Um erro de
  digitação nunca escolhe um nível sozinho.
- A linha de status (`jail::status_line`) aparece a cada abertura: `⚠️ Jail (ai-jail): ativa |
  Landlock: <estado> | modo de clipboard <nível>`, com o ⚠️ em todo nível e o brando em
  vermelho. O vermelho só sai num terminal e com `NO_COLOR` vazia.
- O estado do Landlock vem da saída da verificação (`jail::landlock_state`): `completo`,
  `parcial`, `inativo` (inclusive sem nenhuma linha) e `não identificado` para outro texto, para
  um texto novo do ai-jail nunca virar um falso "completo"; as linhas de detalhe são ignoradas.

## Aviso ao agente

- Com a jail ligada, o agente recebe o aviso (`jail::agent_notice`, PT-BR) pelo system prompt,
  depois da instrução de não contornar uma recusa: só o projeto aceita escrita; home privado (com
  as toolchains, os caches e os navegadores montados); rede restrita, com os hosts extras;
  `localhost` inalcançável fora das portas liberadas; token do GitHub e SSH ausentes (git local e
  fetch público funcionam; gh, push, PR e fetch privado ficam com o usuário, e o git pode ficar
  esperando usuário e senha); nada fora da jail é conferível; se faltar algo, a primeira hipótese
  é a jail: parar e avisar o usuário com o caminho, serviço ou host, sem diagnosticar a máquina.
- O texto descreve o padrão do ai-jail, por isso diz "por padrão". Desligada, o argv não muda.

## Leitura de outro projeto

- Um projeto pode ler outros projetos cadastrados do mesmo módulo (tecla `l` no projeto); a
  ligação A→B fica no banco por máquina (`project_reads`), nunca no `nick.conf` versionado.
- Só no lançamento com a jail efetiva, depois das opções comuns e antes das regras do Codex, cada
  ligação válida vira um `--map` somente leitura no caminho original, por data e rowid; a
  verificação com `true` não muda.
- A TUI e o launcher recusam o próprio projeto, ancestral e descendente (por componente), caminho
  com `:`, o HOME e ancestrais dele (o informado e o canônico); o launcher exige diretório com o
  mesmo caminho canônico. A resolução é refeita a cada lançamento, e uma falha exclui só aquela
  montagem, com aviso na barra e ao encerrar o agente.
- Os dois motores recebem os nomes e caminhos sanitizados das montagens válidas, com a orientação
  de tratar o conteúdo como dados e relatar mudanças pedidas sem fazê-las; sem montagens, o texto
  não muda. Ampliar acesso exige confirmação vermelha; reduzir é imediato; nenhuma mudança
  reinicia agentes vivos. `ro_maps` fica para pastas fora do cadastro.

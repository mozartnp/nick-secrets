# Jail (ai-jail): rede e portas

Vale para a rede da jail (`nick/src/jail/`: `options`, `mcp_hosts`, `nick_hosts`,
`allow_hosts.txt`) e para as chaves `JAIL_ALLOW_HOSTS` e `JAIL_FORWARD_PORTS`.

## Hosts

- A rede da jail é a padrão do ai-jail (API do agente, registries de pacotes e GitHub) mais os
  hosts que o nick passa, cada um num `--allow-host` (libera também os subdomínios e soma à
  lista padrão). Cada host liberado é mais um canal de saída de dados.
- Hosts dos MCPs remotos, pelas chaves que já existem (`jail::mcp_hosts`, só com `"true"`
  exato, nesta ordem): com `JIRA_ENABLED`, `mcp.atlassian.com`, `auth.atlassian.com` (servidor
  OAuth do endpoint v2: a renovação do token acontece dentro da jail) e
  `api.media.atlassian.com` (anexos e mídias do Jira); com `SENTRY_ENABLED`, `mcp.sentry.dev`.
  O login OAuth do MCP é feito fora da jail; o token fica em `~/.claude`, que a jail monta.
- Jira ou Sentry self-hosted vão em `JAIL_ALLOW_HOSTS`.
- A lista padrão do nick é o arquivo de dados `nick/src/jail/allow_hosts.txt`, embutido no
  binário (`jail::NICK_HOSTS_TEXT`): um dev inclui um host sem chamar o agente. Um host por
  linha; linha em branco, `#` e espaços em volta são ignorados. Mudá-la exige recompilar
  (`make install`), e um host inválido nela quebra a compilação.
- Na lista padrão entra só o que vale para todo projeto; o que é de um projeto vai no
  `JAIL_ALLOW_HOSTS` dele (no `.nick/nick.conf` commitado: o time herda e o PR revisa).
- Os testes leem o próprio `allow_hosts.txt` (incluir um host não quebra nada), conferem que todo
  host passa na validação e que a documentação do Claude está lá.
- Ordem dos `--allow-host`: os dos MCPs, depois os de `JAIL_ALLOW_HOSTS`, depois os da lista
  padrão, na verificação e no lançamento.
- Validação, só com a jail ligada: só nome de host (minúsculas, números, ponto e hífen, com
  ponto; sem `https://`, porta, caminho ou curinga). Um host errado para com a mensagem que cita
  só o host errado (os dos MCPs são sempre válidos); um erro na lista padrão cita o arquivo, não
  a configuração do projeto. Host repetido é aceito.
- O aviso ao agente cita os hosts da lista padrão e diz que outro site é recusado com "proxy
  refused the connection": não contornar, e avisar o usuário qual host faltou, que ele pode
  liberar em `JAIL_ALLOW_HOSTS`.
- Não use `--prompt-hosts` do ai-jail (notificação no desktop pedindo Permitir/Negar), nem
  `--no-network` (com `--allow-host`, derruba a lista padrão) nem `--network` (não combina com
  `--allow-host`; um `network = true` global faz a verificação falhar).

## Portas de `localhost`

- A jail tem a própria rede: serviços da máquina (ex: o banco do Docker dos testes) ficam
  inalcançáveis, menos as portas de `JAIL_FORWARD_PORTS` (chave de texto, portas separadas por
  espaço, padrão `""`), uma `--forward-port` por porta, depois dos hosts, na verificação e no
  lançamento.
- Validação, só com a jail ligada: cada porta é um número de 1 a 65535, sem zero à esquerda e
  sem repetir; um erro para com o valor, o arquivo e o formato, sem a lista de requisitos (um
  erro de digitação nunca abre outra porta nem chega ao ai-jail como opção).
- O nick nunca lê as portas do `.env` do projeto (nomes e formatos variam, e é um arquivo cheio
  de segredos). Cada porta dá ao agente acesso total ao serviço dela: o comentário do esqueleto
  e o README dizem isso. O aviso ao agente diz quais portas ele alcança.

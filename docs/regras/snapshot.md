# Código revisado guardado quando o Review reprova

Vale para `nick/src/snapshot.rs` e para as refs `refs/nick/review/<ID>/<rodada>`.

- Quando a última rodada do bloco `nick-review` do `review.md` está reprovada, o nick guarda o
  código daquele momento num commit fora das branches, na ref `refs/nick/review/<ID>/<rodada>`.
  Só a última rodada, e só reprovada.
- O commit traz: os rastreados com as mudanças locais (não a versão staged) e os não rastreados
  que o `.gitignore` não ignora (os apagados ficam fora); o `review.md` da rodada, pelos bytes
  que o nick já leu (`hash-object` e `update-index --cacheinfo`, nunca `add -f`); a lista de
  defeitos `.nick/docs/<ID>/defeitos-rodada-<N>.md` (`docs::defects_document`, um `- [ ]
  (<gravidade>) <texto>` por linha com `(alta)`, `(média)`/`(media)` ou `(baixa)`, o texto sem o
  marcador de lista e sem o primeiro marcador de gravidade, até 300 caracteres); a mensagem com
  `ticket`, `rodada`, `gravada_em`, `capturado_em` (UTC), `origem` e `fora_por_parecer_segredo`
  (só os nomes); o `HEAD` como pai; autor e committer fixos, `nick <nick@localhost>`, por
  variáveis de ambiente.
- "Já guardado" é a própria ref: a criação usa `update-ref <ref> <commit> ""`, então duas
  capturas ao mesmo tempo não se sobrescrevem.
- Se um agente de Desenvolvimento do ticket foi aberto, ou recebeu uma devolução (`devolucao.md`),
  depois do `gravada_em` da rodada, a captura é pulada. A comparação é de instantes (`snapshot::opened_after`), nunca de texto; um horário
  inválido conta como "depois". O horário vem de `usage_agents` e de
  `development_deliveries` (sobrevivem à exclusão do agente).
- Gatilhos, todos por `snapshot::capture_last`: a coleta em segundo plano que lê o `review.md`; o
  `App::open_agent` antes de abrir um Desenvolvimento de ticket (síncrono, antes do `agents::open`
  e do `spawn`); e a devolução, antes da colagem e da retomada. Fora da coleta, a mensagem da
  captura vem antes de qualquer outra.
- `snapshot::code_version` dá a versão do código que a suíte antes do Review verificou (commit,
  branch, mudanças locais e o hash da árvore), pelos mesmos passos da captura num índice
  temporário, com os objetos também numa pasta temporária: não cria ref nem escreve no projeto. O
  `.nick/` fica fora mesmo quando versionado (os logs e o `review.md` mudam durante o trabalho),
  e o que parece segredo também (limitação: uma mudança só nele não muda a versão).
- Falhas (projeto sem git, git ausente, erro, prazo estourado) nunca impedem a coleta nem a
  abertura do agente; o aviso aparece uma vez por projeto, ticket e rodada em cada execução.
- Nada sai da máquina: o nick nunca roda `push`, `fetch`, `pull`, `clone`, `gc` nem `remote`
  (estrutural `snapshot_git_violations` em `tests/agent.rs`). As refs ficam em `refs/nick/*`, fora
  de `refs/heads/*` e `refs/tags/*`; o nick avisa quando há um remoto espelho configurado.
- Configuração do git: vale a do usuário (`core.excludesFile` decide o ignorado), com
  `core.hooksPath=/dev/null`, `gc.auto=0`, `maintenance.auto=false`, `core.fsmonitor=false`,
  `GIT_OPTIONAL_LOCKS=0`, `GIT_TERMINAL_PROMPT=0`, stdin nulo, `LC_ALL=C` e `commit-tree
  --no-gpg-sign` por cima. As variáveis que apontariam o git para outro lugar (`GIT_DIR`,
  `GIT_WORK_TREE`, `GIT_INDEX_FILE`, `GIT_*_PATHSPECS` e afins) não são herdadas.
- Toda chamada roda com `-C <toplevel>` e `GIT_INDEX_FILE=<tmp>/index`, num diretório temporário
  fora do projeto. Nada é escrito no projeto pelo Rust: o git grava só objetos e a ref nova.
- O índice temporário começa de uma cópia do índice do projeto (lido, nunca escrito), com
  `read-tree -m HEAD`, para o refresh reler só o que mudou; se falhar, vale o `read-tree HEAD`.
- O executor com prazo é do `snapshot.rs`: 5 s por comando e 15 s na captura toda, cada comando
  num grupo de processos próprio (SIGKILL no prazo), com stdout e stderr drenados em threads.
- Arquivo com cara de segredo (`snapshot::secret_like`, lista fixa, sem chave no `nick.conf`,
  comparada em minúsculas; as regras de nome valem para o último componente, a de pasta para
  qualquer pasta do caminho): não rastreado não entra (só o nome vai no aviso); rastreado e
  modificado entra na versão do `HEAD`, com aviso. A lista é larga de propósito (um falso
  positivo custa um aviso, um falso negativo vaza):
  - nome `.env`, ou começando com `.env.`, menos `.env.example`, `.env.sample` e
    `.env.template`;
  - extensões `.pem`, `.key`, `.p12`, `.pfx`, `.jks`, `.keystore`, `.crt`, `.cer`, `.der`,
    `.kdbx`, `.tfvars`, `.tfstate`, `.ovpn`, `.asc`, `.gpg`, `.ppk`, `.p8` e `.kubeconfig`;
  - nomes começando com `id_rsa`, `id_dsa`, `id_ecdsa` ou `id_ed25519`;
  - nomes `.npmrc`, `.pypirc`, `.netrc`, `.git-credentials`, `.htpasswd`, `.dockercfg`,
    `.envrc`, `.pgpass` e `kubeconfig`;
  - nomes começando com `credentials` ou contendo `secret`, e `service-account*.json`;
  - qualquer arquivo dentro de uma pasta `.ssh`, `.aws`, `.gnupg` ou `.docker`.
- Os helpers de git dos testes: `docs::test_support::git` (unidade) e `tests/common/git.rs`
  (integração), com config isolada, `main` como primeira branch e autor fixo.
- O nick não lista nem apaga as refs. Com o git:

```sh
git for-each-ref refs/nick/review            # listar
git show refs/nick/review/<ID>/<N>           # inspecionar (mensagem e diff contra o HEAD de então)
git show refs/nick/review/<ID>/<N>:.nick/docs/<ID>/defeitos-rodada-<N>.md
git update-ref -d refs/nick/review/<ID>/<N>  # apagar uma
git for-each-ref --format='delete %(refname)' refs/nick | git update-ref --stdin  # apagar todas
```

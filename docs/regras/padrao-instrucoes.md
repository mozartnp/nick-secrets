# Padrão de instruções (o que o nick oferece aos projetos)

Vale para `nick/src/instructions.rs`, `nick/src/instructions/`, `nick/src/stacks.rs`,
`nick/src/stacks/`, `docs.rs::adopt_instructions` e `docs/instrucoes.md`. O padrão em si é o
modelo `nick/src/instructions/instrucoes.md`; este arquivo é sobre o código que o oferece.

- `nick/src/instructions.rs` só lê (nomes, limites, modelos `include_str!`, `inspect`, a
  conferência `check`, `missing`, `fingerprint`). As escritas no projeto ficam em
  `docs.rs` (`adopt_instructions`); o registro fica no banco (`instruction_cleanups`) e o gancho
  do Concluído em `tickets::instructions_after_stage`, chamado depois do `Ok` de `change_stage`.
- Limites (constantes, reusadas pela validação): `AGENTS.md` + `CLAUDE.md` ≤ 16 KiB (metade dos
  32 KiB padrão do `project_doc_max_bytes` do Codex); `QUALITY.md` ≤ 16 KiB; cada
  `docs/regras/*.md` ≤ 8 KiB (aviso); registro do histórico ≤ 6 linhas; o arquivo antigo de
  regras, se ficar, ≤ 4 KiB.
- Nunca sobrescreve nem segue link: cada caminho é aberto a partir da raiz do projeto com
  `openat`, pasta por pasta, com `O_NOFOLLOW` (crate `nix`); cada arquivo é criado com `O_EXCL`;
  a linha `!HISTORY.md` só é acrescentada ao fim do `.nick/.gitignore` pelo mesmo descritor em
  que ele foi lido, e só quando ela falta.
- A linha `!HISTORY.md` é sempre exigida (`has_history_line`, a mesma leitura na inspeção e na
  adoção). Com ela presente, quem decide é o `git check-ignore -v` (`snapshot::check_ignore`,
  com o executor da captura); o nick não interpreta padrões. Saída 0 com regra que não começa
  com `!` = conflito para ajuste manual (`Failure::HistoryIgnored`); erro do git =
  `Failure::HistoryUnchecked` (sem falso positivo); fora de repositório vale a linha.
- `CLAUDE.md` do padrão: exatamente uma linha `@AGENTS.md`, mais linhas em branco e comentários
  de uma linha; vazio, só comentários ou dois imports reprovam. Só um `CLAUDE.md` com outra linha
  (`has_rules`) impede oferecer o `AGENTS.md`: o nick nunca cria um `AGENTS.md` ao lado de um
  `CLAUDE.md` próprio (o Codex usa o `CLAUDE.md` só sem `AGENTS.md`); quem o cria é o ticket de
  migração.
- Sem falso positivo: o ticket de migração nasce marcado na mesma transação da criação
  (`Db::insert_instruction_ticket`, `BEGIN IMMEDIATE`, um por projeto); o "antes" é medido na
  criação e o "depois" só num Concluído com a conferência aprovada; Rejeitado não registra; sair
  de Concluído anula.
- O formulário do Tech Leader do ticket de migração abre com o título e com
  `tickets::MIGRATION_BRIEF` (modelo `nick/src/instructions/migracao_tech_leader.md`), editável.
  O nick grava `.nick/docs/<ID>/instrucoes.md` ao abrir esse Tech Leader; o padrão não fica no
  projeto.
- A sentinela do `AGENTS.md` é texto visível (`Fim das instruções: <ID>.`): o Claude Code tira
  os comentários HTML antes do contexto.
- O Dev manda ler o `QUALITY.md` antes de escrever código; o Review cobra as regras dele e as que
  valem sempre (`AGENTS.md`, ou o `CLAUDE.md` sem ele), citando os arquivos. Nenhum prompt copia
  essas regras, e o PO e o Tech Leader não recebem o `QUALITY.md`.
- Biblioteca de qualidade por stack em `nick/src/stacks/` (`stacks.rs`), só com boas práticas
  reconhecidas e a fonte de cada uma; as fontes entram na lista padrão de hosts da jail. A escolha
  é pela `STACK_DESCRIPTION` e pelos arquivos do projeto; o Tech Leader a propõe e o operador a
  aplica.
- Os templates Markdown de prompt (pasta `templates/` com `${VAR}`) e as regras de permissão dos
  agentes (`<projeto>/.claude/settings.json` com "permissions", `.rules` do Codex com
  `prefix_rule(`) também são stacks da biblioteca (`prompts.md`, `agent-permissions.md`): o que vale
  para qualquer projeto fica nelas, e as regras próprias do nick sobre esses arquivos continuam em
  `docs/regras/prompts.md`, `claude.md` e `codex.md`.
- O diálogo de adoção abre depois de um `create_config` com sucesso (não quando a configuração já
  existia); `Esc` não grava nada.

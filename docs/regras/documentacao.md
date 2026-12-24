# Documentação

Vale para `README.md`, `FAQ.md` e `docs/*.md` (fora `docs/regras/`).

- O `README.md` descreve uso e comportamento estável: como rodar, de onde vem a configuração e
  em que ordem, a regra de formato, o que é versionado onde, notas de migração.
- Listas que crescem a cada ticket (chaves de configuração, quais etapas usam cada flag, opções
  de menu) não vão para o README: ficam no código, nas instruções do projeto ou nos comentários
  do `nick.conf` que o nick cria. O README remete a essas fontes em vez de copiá-las.
- A fonte única da lista de chaves da configuração do projeto é o `config::NICK_KEYS`
  (`nick/src/config.rs`), de onde saem o esqueleto, o formulário e os avisos.
- O README não traz um exemplo de arquivo de configuração completo (teria de listar todas as
  chaves): o exemplo completo é o `nick.conf` que o nick cria, e o README só ilustra o formato
  com uma linha preenchida.
- O README não tem teste que pegue desatualização: ao mudar uma frase dele, confira contra o
  comportamento do código (já aconteceu de uma frase mexida continuar errada).

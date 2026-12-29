# Dependências e licença

Vale para `nick/Cargo.toml`, `nick/Cargo.lock`, `nick/deny.toml` e `LICENSE`.

- O nick é `GPL-3.0-only`: o `LICENSE` da raiz tem o texto integral da FSF, sem alterações (o
  teste confere o `sha256sum`), o `[package]` do `nick/Cargo.toml` tem `license =
  "GPL-3.0-only"`, e o `README.md` tem a seção "Licença".
- O `make test` roda `cargo deny --locked check licenses` (só a subcheck `licenses`). A lista
  aceita fica em `nick/deny.toml`, só com a seção `[licenses]`: só licenças que a FSF lista como
  compatíveis com a GPL-3.0, cada uma conferida à mão nessa lista antes de entrar. Nunca
  acrescente uma licença só para a checagem passar.
- Ficam de fora: `GPL-2.0-only` e `LGPL-2.1-only`, `AGPL-*`, `SSPL`, `BUSL`, proprietárias e
  pacote sem licença; `GPL-2.0-or-later` entra.
- Sem `[graph] targets`: a checagem cobre as dependências de todos os alvos. O grafo checado é o
  das features ativas (`cargo deny list` mostra o que ele vê), não o `Cargo.lock` inteiro.
- Versões fixadas: `ratatui` 0.30.2, `crossterm` 0.29.0 e `rusqlite` com a feature `bundled` (o
  SQLite compilado no binário). Dependência só de teste vai em `[dev-dependencies]` (ex: o
  `serde_json` dos testes das regras do Claude), nunca no binário. O `rusqlite` aparece também ali,
  só pela feature `trace` dos testes que contam consultas.
- Sem crate de migração, de data nem `dirs`/`directories`: a versão do esquema é o
  `PRAGMA user_version`, e o diretório de estado sai de duas variáveis de ambiente.

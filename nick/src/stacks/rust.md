## Rust

Vale para: <pastas ou extensões do projeto>

- `cargo fmt` e `cargo clippy -- -D warnings` limpos.
- Erros com `Result` e `?`; nada de `unwrap`/`expect` fora de teste ou de invariante explicada.
- Nomes da RFC 430: `snake_case`, tipos em `CamelCase`, constantes em `SCREAMING_SNAKE_CASE`;
  conversões `as_`/`to_`/`into_` conforme o custo.
- Estados como `enum`, não como `bool` ou texto; `match` exaustivo, sem `_` que esconda uma
  variante nova.
- Empreste em vez de clonar; parâmetros como `&str` e `&[T]`.
- Todo `unsafe` com um comentário `// SAFETY:`.
- Testes de unidade no módulo (`#[cfg(test)]`), de integração em `tests/`.

Fonte: Rust API Guidelines (rust-lang.github.io/api-guidelines); The Rust Book, caps. 9 e 11
(doc.rust-lang.org); Clippy (rust-lang.github.io/rust-clippy).

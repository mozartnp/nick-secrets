## JavaScript

Vale para: <pastas ou extensões do projeto>

- `const` por padrão, `let` quando muda, nunca `var`; igualdade estrita (`===`).
- Código em módulos (`import`/`export`), sem variáveis globais.
- Toda promessa é tratada: `await` dentro de `try`, ou `.catch`; nenhuma promessa solta.
- Nunca insira texto do usuário como HTML (`innerHTML`): use `textContent` ou o escape do
  framework.
- Nada de `console.log` esquecido no código entregue.
- Rode o lint (ESLint, regras recomendadas) antes de entregar.

Fonte: MDN Web Docs ("Strict equality", "JavaScript modules", "Using promises", "innerHTML:
security considerations"); ESLint, regras recomendadas (eslint.org).

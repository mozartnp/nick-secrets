## TypeScript

Vale para: <pastas ou extensões do projeto>

- `strict` ligado no `tsconfig`; nunca `any`: use `unknown` e estreite o tipo.
- Nada de `@ts-ignore`; se for inevitável, `@ts-expect-error` com o motivo.
- Dado externo (API, armazenamento) tem tipo gerado ou validado na borda, nunca suposto.
- União discriminada em vez de vários booleanos combinados; constantes `as const` em vez de
  textos soltos.
- Nenhuma promessa solta (`no-floating-promises`).
- Rode o typecheck (`tsc --noEmit`) e o lint (typescript-eslint) antes de entregar.

Fonte: TypeScript Handbook ("strict", "Narrowing", "unknown") em typescriptlang.org;
typescript-eslint, configuração recomendada (typescript-eslint.io).

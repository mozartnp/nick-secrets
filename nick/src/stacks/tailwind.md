## Tailwind CSS

Vale para: <pastas ou extensões do projeto>

- Use os tokens do tema (cores, espaçamentos, fontes) em vez de valores arbitrários
  (`text-[#123456]`, `mt-[13px]`).
- Escreva cada classe por inteiro no código: nunca monte o nome por concatenação
  (`bg-${cor}-500`), que o Tailwind não detecta.
- O padrão repetido vira componente ou variante, não `@apply` espalhado.
- Mobile first: a classe sem prefixo é a do celular; `sm:`, `md:` e `lg:` acrescentam para telas
  maiores.
- Todo elemento interativo tem estado de foco visível (`focus-visible:`).
- Ordene as classes com o plugin oficial do Prettier (`prettier-plugin-tailwindcss`).

Fonte: Tailwind CSS docs, "Theme variables", "Detecting classes in source files", "Reusing
styles", "Responsive design" e "Hover, focus, and other states" (tailwindcss.com).

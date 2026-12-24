# Qualidade de código

Leia este arquivo antes de escrever, mudar ou revisar código neste projeto. As regras gerais
valem para todo código; cada seção de stack vale para o código daquela stack.

## Regras gerais

- Antes de criar algo novo, procure o que já existe no projeto (código, dependências,
  convenções) e prefira reaproveitar ou estender; o código novo é escrito do jeito do código
  parecido que já existe.
- Mantenha o código DRY: cada regra ou conhecimento mora num lugar só. Antes de copiar um
  trecho, extraia o que é comum (função, constante, bloco), desde que o reuso seja real.
- Siga os princípios de Clean Code: nomes que dizem o que a coisa é; funções pequenas, com uma
  responsabilidade; sem código morto nem comentário que só repete o código; erros tratados de
  forma explícita, nunca engolidos.
- Sem valores mágicos: números e textos com significado (códigos, estados, permissões) viram
  uma constante ou um nome que diz a intenção.
- Entre uma solução esperta e uma legível, escolha a legível: explícito é melhor que
  implícito.

<!-- Regras de código do projeto que valem em toda stack: uma por item, no imperativo. -->

## Ferramentas

<!-- O que um formatador ou linter confere vira uma linha:
"Rode `<comando>` antes de entregar". -->

<!-- Uma seção por stack do projeto (ex: "## Python", "## Django", "## React"), começando por
"Vale para: <pastas ou extensões>". -->

## React

Vale para: <pastas ou extensões do projeto>

- Siga as Regras do React: componentes e hooks puros durante a renderização; hooks só no topo
  de um componente ou de um hook próprio, nunca em condição ou laço; nunca mute props nem
  estado.
- Guarde o mínimo de estado: derive o resto durante a renderização, em vez de sincronizar com
  `useEffect`.
- `useEffect` só para sincronizar com algo externo, com as dependências completas
  (`eslint-plugin-react-hooks`).
- `key` estável e única em listas, nunca o índice de uma lista que muda de ordem.
- Componentes pequenos, de uma responsabilidade; lógica repetida vira hook próprio.
- Dado do servidor numa biblioteca de cache de requisições, não em `useEffect` + `useState`.
- Acessibilidade: elementos semânticos, `label` em todo campo, `alt` em toda imagem.
- Teste pelo que o usuário vê (Testing Library: por papel e texto), não pela implementação.

Fonte: react.dev: "Rules of React", "You Might Not Need an Effect", "Rendering Lists"; Testing
Library, "Guiding Principles" (testing-library.com).

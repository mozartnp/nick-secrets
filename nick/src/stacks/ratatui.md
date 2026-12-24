## TUI com ratatui

Vale para: <pastas ou extensões do projeto>

- Separe estado, atualização e desenho: o desenho só lê o estado; as teclas mudam o estado.
- Restaure o terminal sempre: modo raw e tela alternativa desfeitos na saída e no pânico
  (hook de pânico).
- Desenhe para qualquer tamanho: trate o redimensionamento, corte com reticências e nunca
  entre em pânico com área pequena.
- Não bloqueie o laço de eventos: trabalho demorado em outra thread ou com prazo.
- Informação nunca só por cor: marque também com texto ou símbolo.
- Teclas consistentes e mostradas na tela (barra de ajuda); `Esc` cancela.
- Teste a tela com o `TestBackend`, comparando o buffer.

Fonte: Ratatui docs: "The Elm Architecture", "Panic Hooks" e "Testing with TestBackend"
(ratatui.rs).

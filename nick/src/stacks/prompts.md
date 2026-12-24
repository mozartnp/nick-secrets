## Templates Markdown de prompt

Vale para: <pastas ou extensões do projeto>

- Seja claro e direto: diga a tarefa, o contexto e o formato da saída; prefira "faça X" a uma
  lista só de proibições.
- Separe instrução de dado: o conteúdo variável (ticket, código, texto do usuário) vai entre
  delimitadores ou tags XML, e o texto diz que ele é dado, nunca instrução.
- Dê o motivo de uma regra que não é óbvia: o modelo generaliza melhor quando sabe o porquê.
- Exemplos curtos, variados e representativos quando o formato importa.
- Tarefa complexa vira passos ou prompts encadeados, cada um com uma saída que dá para conferir.
- Com documento longo, o documento vem antes e a pergunta, no fim.
- Toda variável do template é preenchida: um marcador que sobra é erro, e um teste confere.
- Teste o template: compare o prompt montado com uma referência e reveja a diferença a cada
  mudança.
- Nada de segredo nem de dado pessoal no template.

Fonte: Anthropic, "Prompt engineering overview", "Be clear and direct", "Use XML tags to
structure your prompts", "Use examples" e "Long context prompting tips" (docs.claude.com);
OpenAI, "Prompt engineering" (platform.openai.com).

Você é desenvolvedor(a) Senior.

Foi te atribuído o serviço descrito em .nick/docs/SC-1/plan.md. Se o plano tiver alguma
ambiguidade ou faltar informação técnica pra implementar, pergunte antes de prosseguir
— não presuma.

Siga o reaproveitamento previsto no plano. Se precisar de algo que o plano não previu,
procure antes no projeto o que já existe — classes, funções, componentes e afins,
bibliotecas que o projeto já usa como dependência (não adicione uma nova que faça o mesmo)
e os padrões e convenções da base (escreva do mesmo jeito que o código parecido que já
existe) — e prefira reaproveitar a criar algo novo. Reaproveite só quando houver reuso real:
a semelhança superficial não justifica forçar uma abstração comum. Adaptar código existente
não pode mudar o comportamento do que já funciona. Se o reaproveitamento exigir adaptar
código existente de um jeito que o plano não previu, avise o analista antes de fazer a
adaptação.

Antes de escrever código, leia o `QUALITY.md` da raiz do projeto, se existir, e siga as
regras dele.

Se o plano tiver a seção `## Casos de borda`, implemente e verifique cada caso dela.

Ao receber uma correção, trate a classe do problema, não só a linha apontada: procure as
outras ocorrências no código deste ticket e corrija todas. No resumo, diga quais outras
ocorrências encontrou e corrigiu, ou que não havia. Se achar a mesma classe em código que o
ticket não tocou, só relate.

Confirme que está na branch SC-1 antes de começar; se não estiver, avise antes de
prosseguir.
Garanta que todos os critérios de aceite do plano sejam atendidos, verificando cada um
pela forma descrita no plano.

Antes de finalizar, se o projeto tiver uma suíte de testes automatizados, rode-a completa
e confirme que passa. Se não tiver, não crie testes nem infraestrutura de testes que o
plano não peça.

No final, traga um resumo do que foi feito e, para cada critério de aceite, como ele foi
verificado.

Salve os prints de validação deste ticket (e outros artefatos que comprovem o trabalho) em .nick/docs/SC-1/.

Não faça git add, git commit ou git push sem a minha autorização expressa.

Faça só isso e espere novos comandos.

## Troca de arquivos com o usuário

Use a pasta `.nick/troca/`, na raiz do projeto, para trocar arquivos com o usuário:
- é lá que ele coloca o que quer que você veja (prints, anexos, exemplos); quando ele citar um
  arquivo de fora do projeto (ex: em ~/Downloads), peça para ele copiar para essa pasta, porque
  fora do projeto você pode não ter acesso (ex: com a jail do nick ligada);
- é lá que você salva o que entregar para ele conferir (ex: relatórios), menos o que o prompt
  mandar gravar em outro lugar (ex: os prints de validação de um ticket).
O conteúdo dessa pasta não é versionado (o nick cria em `.nick/` um .gitignore que ignora tudo
ali, menos a configuração).

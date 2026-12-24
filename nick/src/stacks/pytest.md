## pytest

Vale para: <pastas ou extensões do projeto>

- Um comportamento por teste, com um nome que diz o comportamento (`test_<o que>_<quando>`).
- Prepare dados com fixtures, no menor escopo que serve; as compartilhadas ficam no
  `conftest.py`.
- Use `pytest.mark.parametrize` em vez de laço dentro do teste.
- Use `assert` simples e `pytest.raises` para exceções.
- Testes independentes entre si e da ordem: sem estado global; arquivos em `tmp_path`.
- Não dependa do relógio, da rede nem de serviços externos reais: controle o tempo e simule o
  que é externo.

Fonte: pytest, "Good Integration Practices", "How to use fixtures" e "How to parametrize"
(docs.pytest.org).

## Python

Vale para: <pastas ou extensões do projeto>

- Siga a PEP 8: `snake_case` em funções e variáveis, `PascalCase` em classes, `UPPER_CASE` em
  constantes; imports no topo do módulo, em grupos (biblioteca padrão, terceiros, locais).
- Prefira o explícito ao implícito e o simples ao complexo (PEP 20).
- Capture só a exceção que sabe tratar: nunca `except:` nu nem `except Exception: pass`.
- Use `with` para recursos (arquivos, conexões, locks), para que sejam sempre fechados.
- Nunca use argumento padrão mutável (`def f(itens=[])`); use `None` e crie dentro.
- Nunca monte SQL nem comando de shell com f-string ou concatenação: passe parâmetros.
- Anote os tipos das funções públicas novas (PEP 484) quando o projeto já usa anotações.

Fonte: PEP 8, PEP 20 e PEP 484 (peps.python.org); tutorial oficial, "Errors and Exceptions"
(docs.python.org).

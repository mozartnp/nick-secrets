## Django

Vale para: <pastas ou extensões do projeto>

- Siga as filosofias de design do Django: baixo acoplamento (a view não conhece o interno do
  model; o template não tem regra de negócio), DRY, explícito, menos código e consistência.
- A regra de negócio fica nos models, managers ou serviços; a view só orquestra.
- ORM sem N+1: `select_related`/`prefetch_related`; filtre e agregue no banco, não em Python;
  `exists()`/`count()` em vez de carregar tudo; `F()` e `update()` contra condição de corrida.
- Valide toda entrada em forms ou serializers antes de usar.
- Segurança: ORM ou parâmetros (nunca SQL montado com texto), CSRF ligado, escape automático
  dos templates (nada de `mark_safe`/`|safe` em dado do usuário), permissão checada em toda
  view.
- Toda mudança de schema numa migração versionada; nunca edite uma migração já aplicada;
  migração de dados separada da de schema.
- Datas com fuso: `USE_TZ = True` e `timezone.now()`.
- Configuração e segredos por ambiente, nunca no código; `manage.py check --deploy` antes de
  produção.

Fonte: Django docs: "Design philosophies", "Database access optimization", "Security in
Django", "Migrations", "Time zones" e "Deployment checklist" (docs.djangoproject.com).

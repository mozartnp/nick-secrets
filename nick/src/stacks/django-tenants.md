## django-tenants

Vale para: <pastas ou extensões do projeto>

- O que é de todos os tenants (tenants, domínios, dados de referência globais) fica nas
  `SHARED_APPS`; o resto, nas `TENANT_APPS`.
- Toda consulta roda no schema do tenant da requisição; fora dela (comando, tarefa agendada,
  teste), entre no tenant de forma explícita com `tenant_context` ou `schema_context`.
- Migrações com `migrate_schemas`, nunca `migrate`; comando de gestão por tenant com
  `tenant_command` ou `all_tenants_command`.
- Nada de um tenant em cache, arquivo ou variável global sem o schema na chave ou no caminho.
- Teste o isolamento: o dado de um tenant não aparece em outro.

Fonte: django-tenants docs, "Installation", "Using django-tenants", "Tenant-aware commands" e
"Tests" (django-tenants.readthedocs.io).

## Django REST Framework

Vale para: <pastas ou extensões do projeto>

- O serializer valida a entrada e declara a saída; a view não usa `request.data` sem ele.
- Autenticação e permissão declaradas na view (`permission_classes`), não checagens soltas.
- Toda listagem que pode crescer é paginada, e os filtros são explícitos.
- O queryset da view já traz o que o serializer aninhado usa (`select_related`/
  `prefetch_related`), para não ter N+1.
- Status HTTP corretos: 201 ao criar, 204 sem corpo, 400 para validação, 403 e 404.
- O contrato da API sai do código (schema OpenAPI gerado) e é conferido nos testes.

Fonte: DRF docs: "Serializers", "Permissions", "Pagination" e "Schemas"
(www.django-rest-framework.org).

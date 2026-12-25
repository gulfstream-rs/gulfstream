# OpenAPI document

Every server describes its own API at `/openapi.yaml` as OpenAPI 3.1, with its actual address, route prefixes and header names.

```bash
curl -o gulfstream.yaml http://localhost:8080/openapi.yaml
```

Use it to generate a client:

```bash
npx openapi-typescript gulfstream.yaml -o gulfstream.d.ts
```

or to try requests in tools such as Bruno, Insomnia and Postman. A test keeps the document and the routes of the server in agreement.

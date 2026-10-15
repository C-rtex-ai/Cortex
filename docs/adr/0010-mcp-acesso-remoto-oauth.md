# ADR 0010 — Acesso remoto ao MCP: OAuth 2.1 no Cortex, aprovação na janela e host público configurado

- **Status:** aceito (extensão da Sessão 6; validado ponta a ponta na app real com um cliente OAuth que imita o ChatGPT atrás do túnel). Numerado 0010 porque a S7 publicou o ADR 0009 (runtime adapters) em paralelo.
- **Data:** 2026-10-10
- **Contexto:** o ChatGPT, conectado como conector MCP por um túnel (VS Code Dev Tunnels), recebia "o servidor MCP negou o acesso". Diagnóstico com evidência:
  1. a porta encaminhada pelo VS Code é privada por padrão (exige login GitHub, que o backend do ChatGPT não faz);
  2. o Cortex recusava `Host` não local (`403 mcp.host_not_allowed`) e `Origin: https://chatgpt.com` (`403 mcp.origin_not_allowed`);
  3. conectores do ChatGPT só autenticam por OAuth ou "sem autenticação", e o Cortex exigia um `Bearer` estático e não tinha endpoints OAuth (`/.well-known/oauth-protected-resource` → 404).

  O ADR 0008 era deliberadamente só local. Este ADR muda o modelo de ameaça: o MCP pode ser alcançado da internet e controla Agents que executam código na máquina do usuário.
- **Decisões confirmadas com o usuário:** OAuth 2.1 no próprio Cortex, que é authorization server e resource server ao mesmo tempo; um cliente remoto autorizado pode tudo o que o usuário pode. O consentimento é dado **na janela do Cortex** e é revogável.

## Por que a aprovação acontece na janela do Cortex, digitando o código

A página `/authorize` é servida pelo túnel, logo qualquer pessoa na internet pode abri-la. Se ela tivesse um botão "Permitir", um atacante aprovaria o próprio pedido; se pedisse o token do usuário, um segredo de longa duração atravessaria o túnel e ficaria exposto a phishing. Por isso a página só mostra **um código** e manda o usuário aprovar na janela do Cortex.

A revisão adversarial provou que aprovar com um clique não basta. Quem conhece a URL registra um cliente chamado "ChatGPT", com retorno `chatgpt.com`, que são campos escolhidos pelo cliente e não autenticados. Depois abre um pedido idêntico ao verdadeiro e, se o usuário clicar no pedido errado, lê o código no `302` da página de espera e troca pelo token com o próprio PKCE. Por isso:

- a janela **não mostra** o código, e aprovar exige **digitá-lo** como ele aparece na página do navegador que o usuário abriu (estilo RFC 8628). Código errado → `oauth.code_mismatch` e nada muda;
- o pedido de um atacante tem outro código, que o usuário não vê. Aprovar por engano exigiria abrir a página de espera do atacante;
- com mais de um pedido pendente, a janela avisa para aprovar só aquele cujo código o navegador mostra e negar os outros.

## Configuração

`config.json` → `mcp`:

- `public_url` (opcional): origem HTTPS pública que leva a este Cortex, por exemplo `https://abc123-47821.brs.devtunnels.ms`. Aceita só `https://host[:porta]`, sem caminho, query ou fragmento. É guardada na forma canônica que os clientes comparam: host em minúsculas, sem `:443` e sem `/` final. Um valor diferente disso é `config.invalid`.
- Com `public_url`: o `Host` igual ao host dela também é aceito. Ela é a base de `issuer`, `resource` e dos endpoints OAuth para quem chega por esse host; quem chega pelo host local lê a base local.
- Sem `public_url`: a base é `http://127.0.0.1:<porta>`, e o OAuth funciona só para clientes locais.

Para o ChatGPT, o usuário ainda precisa tornar a porta encaminhada **pública** no VS Code: o backend do ChatGPT não faz login no GitHub.

## Endpoints (crate `cortex-mcp`, mesmo listener)

Base `B` = `public_url` para a requisição que chegou pelo host público, senão `http://127.0.0.1:<porta>`; `resource` = `B/mcp`.

| Rota | Função |
| --- | --- |
| `GET /.well-known/oauth-protected-resource` e `…/oauth-protected-resource/mcp` | RFC 9728: `{ resource, authorization_servers: [B], bearer_methods_supported: ["header"], scopes_supported: ["cortex"], resource_name: "Cortex" }` |
| `GET /.well-known/oauth-authorization-server` | RFC 8414: `issuer` = B; `authorization_endpoint` = `B/authorize`; `token_endpoint` = `B/token`; `registration_endpoint` = `B/register`; `response_types_supported` = `["code"]`; `grant_types_supported` = `["authorization_code","refresh_token"]`; `code_challenge_methods_supported` = `["S256"]`; `token_endpoint_auth_methods_supported` = `["none","client_secret_post","client_secret_basic"]`; `scopes_supported` = `["cortex"]` |
| `POST /register` | RFC 7591 (JSON) → `201` com `client_id`, `client_id_issued_at`, `client_name`, `redirect_uris`, `grant_types`, `response_types`, `token_endpoint_auth_method` e, para os métodos com segredo, `client_secret` (+ `client_secret_expires_at: 0`) |
| `GET /authorize` | Valida o pedido; cria uma autorização pendente no Core; `302` para `/authorize/wait?request=<id>` |
| `GET /authorize/wait?request=<id>` | Pendente → página HTML com o código e `<meta http-equiv="refresh" content="2">`. Aprovada → `302` para `redirect_uri?code=…&state=…`. Negada → `302` com `error=access_denied`. Expirada ou desconhecida → página de erro |
| `POST /token` | `application/x-www-form-urlencoded`: `authorization_code` (com `code_verifier`) ou `refresh_token`. Resposta `{ access_token, token_type: "Bearer", expires_in: 3600, refresh_token, scope: "cortex" }` com `Cache-Control: no-store` |
| `POST /mcp` | Como no ADR 0008. O 401 passa a ter `WWW-Authenticate: Bearer resource_metadata="B/.well-known/oauth-protected-resource"`, com `, error="invalid_token"` quando um token foi apresentado e recusado (RFC 6750) |

Regras:

- **Host:** em toda rota, local (`127.0.0.1:<porta>`/`localhost:<porta>`) ou o host de `public_url` (porta 443 implícita ou explícita); senão `403`.
- **Origin:** sem `public_url`, continua como no ADR 0008. Com `public_url`, deixa de ser checado: toda rota que muda estado exige um bearer ou um `code_verifier`, que um navegador não envia entre origens sem preflight (o Cortex não responde a preflight), e a proteção contra DNS rebinding é a checagem de `Host`.
- **`/register`:**
  - `redirect_uris` de 1 a 5, cada uma com até 512 caracteres, sem fragmento, `https://…` ou loopback `http://127.0.0.1[:p]/…`/`http://localhost[:p]/…` (RFC 8252);
  - `client_name` até 100 caracteres (padrão `"Unnamed client"`), sem caractere de controle nem de formatação invisível (bidi, largura zero, BOM), e com ao menos uma letra ou dígito;
  - `token_endpoint_auth_method` ∈ {`none` (padrão), `client_secret_post`, `client_secret_basic`};
  - outros campos são ignorados.

  Erros RFC 7591: `400 {error: "invalid_redirect_uri" | "invalid_client_metadata", error_description}`.
- **`/authorize`:**
  - `client_id` desconhecido ou `redirect_uri` diferente de uma registrada → página de erro, **sem redirecionar**;
  - `response_type` ≠ `code`, `code_challenge` ausente, `code_challenge_method` ≠ `S256`, `resource` presente e diferente do `/mcp` público ou local (uma `/` final é tolerada), ou `scope` com outro valor que não `cortex` → `302` para o `redirect_uri` com `error` (`unsupported_response_type`, `invalid_request`, `invalid_target`, `invalid_scope`) e `state`;
  - tabela de pedidos cheia → `302` com `error=temporarily_unavailable`.
- **`/token`:** `client_secret` por `client_secret_post` ou `Authorization: Basic` conforme o método registrado; comparação em tempo constante; um `client_secret` vazio é ausente. Erros RFC 6749: `400 {error: invalid_request | invalid_grant | unsupported_grant_type}` e `401 {error: invalid_client}`, este com desafio `Basic` só quando o cliente usou Basic.
- **Rotas anônimas não vazam detalhes internos:** um erro que não é uma recusa OAuth sai como `temporarily_unavailable` ou `server_error` com uma referência (o `correlation_id`). A mensagem, que pode nomear arquivos da máquina, fica no log.
- **HTML:** todo texto dinâmico é escapado. `Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'`, `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer`. A página não usa JavaScript.

## Core (`cortex-application`), dono das regras e do estado

Módulo `oauth`. A superfície só faz parse e renderiza; quem decide é o Core.

- **Em memória (limitado):**
  - clientes registrados e ainda não aprovados: até 32, sai o mais antigo **sem pedido em andamento**;
  - pedidos de autorização: até 16, TTL de 5 min. Um cliente tem no máximo um pendente (o novo substitui o seu). Nada de outro cliente nem um pedido aprovado é deslocado: com a tabela cheia, o novo é recusado;
  - códigos de autorização: uso único, TTL de 120 s, até 16;
  - access tokens: TTL de 3600 s, até 256, sai o mais antigo.
- **Persistido (porta `OAuthStore` do domínio, registro `mcp_oauth.json` na infra):**
  - clientes aprovados (`client_id`, `client_name`, `redirect_uris`, `token_endpoint_auth_method`, `client_secret?`, `authorized_at`);
  - refresh tokens (`token`, `client_id`, `expires_at`), válidos por 30 dias e trocados a cada uso. Reapresentar um refresh já trocado revoga a cadeia inteira do cliente e gera `oauth.refresh_reuse_detected` em `Warn`, sem throttle (só um token que já foi válido chega lá).

  Os valores ficam no diretório de dados do usuário, como o token do `mcp.json`.
- **Segredos:** todos vêm do `SecretPort` (64 hex). O `user_code` exibido tem 8 caracteres de um alfabeto sem ambiguidade (`ABCDEFGHJKMNPQRSTUVWXYZ23456789`), no formato `XXXX-XXXX`.
- **PKCE:** `S256` obrigatório; `code_verifier` com 43 a 128 caracteres do conjunto `[A-Za-z0-9-._~]`. SHA-256 vem do crate `sha2` 0.10, que já está no `Cargo.lock` via Tauri, então não há download novo, e é melhor que um hash escrito à mão. O base64url sem padding (só codificação) é uma função pequena, testada com os vetores do RFC 7636.
- **`authenticate`:** passa a aceitar também um access token vivo de um cliente ainda autorizado → `Caller::Client { client_id }`, de `CallerKind::User` (pode tudo o que o usuário pode), descrito nos logs como `client:<client_id>`.
- **Casos de uso:**
  - para a superfície, sem autenticação por natureza: `register_oauth_client`, `begin_oauth_authorization`, `oauth_authorization_outcome`, `exchange_oauth_code`, `refresh_oauth_token`;
  - **só desktop**, sem variante `_as`: `pending_oauth_authorizations` (sem o código), `decide_oauth_authorization(request_id, AuthorizationDecision::{Approve { user_code } | Deny})`, `oauth_clients` e `revoke_oauth_client(client_id)`. Um teste de arquitetura falha se o `cortex-mcp` citar qualquer um deles.
- **Eventos e log:**
  - eventos para a UI: `mcp.authorization_requested`, `mcp.authorization_decided` e `mcp.client_revoked`;
  - log `Info` (sem valor de segredo): `oauth.authorization_approved`, `oauth.authorization_denied`, `oauth.token_issued` (com `grant`) e `oauth.client_revoked`. O `oauth.client_registered` passa pelo throttle (1 a cada 10 s, com `unlogged_registrations`), porque qualquer um que alcance a URL registra;
  - as falhas dos endpoints não autenticados entram no mesmo throttle de recusas do `authenticate` (no máximo 1 registro a cada 10 s).

## Desktop

- **Comandos Tauri:** `list_pending_authorizations`, `decide_authorization`, `list_mcp_clients` e `revoke_mcp_client`. O `core_status` ganha `mcp: { endpoint, public_url } | null`.
- **Eventos:** os três `mcp.*` são encaminhados para a janela.
- **Item "MCP" da sidebar:** antes inerte, passa a abrir a vista MCP:
  - endpoint local e URL pública (ou "somente local");
  - **pedidos de autorização** com nome do cliente, host de retorno, há quanto tempo foi pedido e a validade. Negar é um clique; Aprovar abre um campo para o código do navegador. Com mais de um pendente, a janela mostra um aviso;
  - **clientes conectados** com data de autorização e botão Revogar.

  Com pedido pendente, o item da sidebar mostra um contador.

## Validação

- Testes:
  - 50 de unidade do Core OAuth (registro, PKCE, uso único, expirações, decisão por código, um pedido por cliente sem deslocar outros, rotação e reuso de refresh, revogação, nomes invisíveis, segredo vazio, throttle de log);
  - 62 de unidade do `cortex-mcp` (rotas, host público, `Origin`, formulários, Basic, HTML, erros RFC);
  - 8 de integração HTTP no composition root (fluxo do 401 à chamada de tool, negação, cliente ou retorno desconhecido sem redirecionar, cliente confidencial com Basic, revogação, restart, túnel com `Origin: https://chatgpt.com`, registro inválido);
  - guarda de arquitetura das APIs só do desktop.
- E2E na app real (instância isolada, `public_url` simulando o túnel), com um cliente Node que faz o papel do ChatGPT:
  - percorre discovery pelo 401, DCR com segredo, `/authorize` com PKCE e a página de espera;
  - a **aprovação é feita na janela real** (CDP);
  - segue com troca do código, `initialize` e `list_agents` com o access token, refresh, revogação pela janela (→ 401 e refresh recusado) e `Host` estranho → 403;
  - nenhum token aparece na janela nem no log, e o fechamento é limpo.

## Limitações

- O ChatGPT só alcança o Cortex se a porta do túnel for **pública**. A URL pública não dá acesso sem um pedido aprovado na janela com o código do navegador, mas expõe os endpoints anônimos (registro e pedido de autorização). Eles são limitados e não executam nada. Ainda assim, quem conhece a URL pode **negar serviço**, enchendo a tabela de pedidos por até 5 min: não consegue acesso, mas pode atrapalhar uma conexão em andamento. Desligar o túnel encerra isso.
- O nome e o host de retorno de um cliente são escolhidos por ele: não identificam quem pede. Quem identifica é o código digitado.
- Os tokens ficam em texto no diretório de dados do usuário. Revogar remove o cliente, os refresh tokens e os access tokens em memória.
- Não há escopos finos: o cliente aprovado age como o usuário (decisão do usuário). Escopos e Permission System são da S23.
- Client ID Metadata Documents (MCP 2025-11-25) não estão implementados; o registro é só por DCR.

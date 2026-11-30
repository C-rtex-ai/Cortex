# ADR 0008 — MCP server: Streamable HTTP local hospedado pelo composition root, caller autenticado no Core e gate de permissão básico

- **Status:** aceito (Sessão 6, validada ponta a ponta na app real com o Claude Code como cliente MCP)
- **Data:** 2026-10-07
- **Contexto:** a S6 (TODO 6.1–6.6; Plan §40, §24.8, §60 I-L5/I-S2) expõe o Cortex como MCP server, a primeira superfície externa, sobre **os mesmos casos de uso** da UI. O Plan não fixa transporte. O Core é síncrono (threads `std`, sem runtime async) e vive no processo que segura a trava de instância do diretório de dados (I-L3). Por isso um servidor MCP com Core próprio (stdio) não pode coexistir com o desktop, e os Agents gerenciados nunca conseguiriam chamar de volta (Plan §40.4).

## Decisões (confirmadas com o usuário)

1. **Transporte: MCP Streamable HTTP em `127.0.0.1`**, hospedado junto do Core em execução e iniciado pelo composition root (`cortex-bootstrap`). Só respostas `application/json` (sem SSE; `GET` → 405). Subconjunto HTTP/1.1 escrito sobre `std::net` (uma requisição por conexão, `Connection: close`), **sem dependência nova**. Falha ao abrir o listener só é logada: o Core e a UI seguem (I-L5).
2. **Tools da primeira versão (8):** `list_projects`, `list_agents`, `get_agent_status`, `create_agent`, `start_agent`, `send_message`, `stop_agent`, `poll_agent_events`. Os nomes `snake_case` valem em qualquer cliente (as APIs Claude/OpenAI aceitam só `[a-zA-Z0-9_-]` em nome de tool). `start_agent` existe porque `create_agent` deixa o Agent em `CREATED` e `send` exige `READY`; `list_projects` existe para o cliente achar um `project_id`. **`interrupt` fica para a S7:** nenhum runtime declara a capability, então a tool hoje só devolveria `Unsupported`. `tasks.list` fica para a S8.
3. **Identidade do chamador:** o caller é `user` (quem tem o **token do usuário**, gerado no diretório de dados) ou `agent` (quem tem a **credencial da Session** de um Agent). O Core gera a credencial ao abrir cada Session. Ela vale só enquanto essa Session está `OPENING`/`ACTIVE` e chega ao processo do runtime pelas variáveis de ambiente `CORTEX_MCP_URL` e `CORTEX_MCP_TOKEN`, um mecanismo genérico do Process Manager, sem flag de CLI no adapter.
4. **Ponte de eventos por polling com cursor** (`poll_agent_events{after}`), sobre um feed limitado de eventos de Agent mantido pelo Core. Um cliente lento não bloqueia nada, e agentes LLM conseguem usar polling; notificação MCP eles não consomem.

## Fronteira MCP ↔ Core

```text
Cliente MCP ──HTTP──► cortex-mcp (Presentation)
                       │  transporte, JSON-RPC, schemas das tools, DTOs, mapeamento de erro
                       ▼
                     CortexApi (Application)
                       │  authenticate → CallContext ; *_as(ctx, …) → PermissionCheck → caso de uso
                       ▼
                     Domain (AgentManager, SessionRegistry, …)
```

- O `cortex-mcp` depende **só** de `cortex-application`, como o desktop. Não tem estado de Agent, registry nem regra de negócio: cada tool chama um caso de uso `*_as` do `CortexApi`.
- **Autenticação, autorização e registro das decisões ficam no Core**, e a superfície não decide nada. `CallContext` não tem construtor público: só `CortexApi::authenticate` cria um. Os métodos sem contexto (desktop) delegam aos mesmos `*_as` com um contexto privado `Desktop/user`, ou seja, a UI e o MCP passam pelo mesmo caminho.

### Domain (`cortex-domain`)

- `permission` (novo): `Action` (`ListProjects`, `ListAgents`, `GetAgent`, `ReadAgentEvents`, `CreateAgent`, `SendToAgent`, `StartAgent`, `StopAgent`), em que `as_str()` é o nome da operação do caso de uso (`list_projects`, `list_agents`, `get_agent`, `agent_events`, `create_agent`, `send_to_agent`, `start_agent`, `stop_agent`); `ActionClass` (`Read`, `Write`, `Control`); `CallerKind` (`User`, `Agent`); `Decision` (`Allow`, `Deny`); a porta `PermissionCheck { fn check(&self, caller: CallerKind, action: Action) -> Decision }`; e `BasicPermissions`, a implementação da S6. A S23 troca a implementação por trás da mesma porta.
- Classes: `Read` = listar projetos e Agents, obter Agent, ler eventos; `Write` = `create_agent` (administrativa), `send_to_agent`; `Control` = `start_agent`, `stop_agent`.
- Política `BasicPermissions`: `User` → `Allow` para tudo; `Agent` → `Allow` só para `Read`. Um Agent que manda `send` a outro Agent passaria por fora do Message Bus (S9), por isso é negado.
- `ports::SecretPort { fn new_secret(&self) -> Secret }`. `Secret` ganha `Clone` e `matches(&self, candidate: &str) -> bool`, com comparação em tempo constante para tamanhos iguais.
- `process::EnvVar { name: String, value: Secret }` e `ProcessSpec.environment: Vec<EnvVar>`: variáveis somadas ao ambiente herdado do Cortex. Nunca entram em log, em `ProcessSnapshot.command` nem em `processes.json`.
- `runtime::RuntimeStartRequest.environment: Vec<EnvVar>`: o adapter repassa sem mudar para o `ProcessSpec` (regra do contrato; versão 1 inalterada, campo aditivo).
- `SessionRegistry::is_live(agent_id, session_id) -> bool`: a Session é a atual do Agent e está `OPENING` ou `ACTIVE`.

### Application (`cortex-application`)

- `Origin` (`Desktop`, `Mcp`) e `Caller` (`User`, `Agent { agent_id, session_id }`) dentro de `CallContext { origin, caller }`, que tem só acessores e nenhum construtor público.
- `authenticate(origin, credential: Option<&str>) -> Result<CallContext, CortexError>` (operação `authenticate`, leitura). A credencial é comparada primeiro com o token do usuário e depois com as credenciais das Sessions vivas. Erros (categoria usuário): `auth.credential_missing` e `auth.credential_invalid`, este último também para uma Session já encerrada, com a mesma mensagem nos dois casos para não revelar se ela existiu. O valor da credencial nunca vai para mensagem nem para log.
- `*_as(ctx, …)` para os 8 casos de uso das tools: `list_projects_as`, `list_agents_as`, `get_agent_as`, `create_agent_as`, `start_agent_as`, `send_to_agent_as`, `stop_agent_as`, `agent_events_as`. Todos passam por `run_use_case_as(ctx, action, body)`: correlation id novo, admissão por fase (Read/Write como antes; um Core `STOPPED` recusa sem log), `PermissionCheck`, corpo e log de falha. Os métodos antigos continuam com a mesma assinatura e o mesmo efeito.
- **Registro das decisões:** toda negação gera um erro `permission.denied` (usuário) e o `api.command_failed` de sempre em `Warn`. A remediação de uma negação a um Agent diz para pedir ao usuário, e nenhuma mensagem de autenticação ou permissão aponta onde fica um token. Recusas de credencial (antes de haver caller) são logadas no máximo uma vez a cada 10 s, com o campo `unlogged_refusals`: quem alcança a porta sem credencial não consegue rotacionar o log. Uma escrita ou controle permitido vindo de fora do desktop gera `permission.granted` em `Info`. Para origem não-desktop, o log de falha ganha os campos `origin` (`mcp`) e `caller` (`user` ou `agent:<agent_id>`). O log do desktop fica idêntico.
- **Credencial por Session:** com o MCP ativo, `start_session` gera uma credencial (`SecretPort`) depois da admissão, registra `credencial → (agent_id, session_id)` e põe `CORTEX_MCP_URL` e `CORTEX_MCP_TOKEN` no `RuntimeStartRequest.environment`. A validade é conferida na resolução, com `SessionRegistry::is_live`, então nenhum caminho de fim de Session (stop, crash, falha de start, shutdown) precisa lembrar de revogar. Entradas mortas são removidas na resolução e a cada emissão. Com o MCP desligado, nada é emitido e o ambiente fica vazio.
- **Feed de eventos de Agent** (`events.rs`): um subscriber registrado em `CortexApi::new` copia `agent.created`, `agent.state_changed` e `agent.removed` para um anel de 256 `AgentEvent { seq, agent_id, timestamp, change }`, com `change` = `Created | StateChanged { from, to, reason, failure_code } | Removed`. É push O(1) sob um lock curto, no thread do publicador, e nenhum outro tipo de evento entra. `agent_events_as(ctx, after)` devolve `AgentEventSlice { events, dropped, next_after }` com a semântica do `OutputBuffer::since`. A numeração começa no instante do start do Core em microssegundos desde a época Unix, de modo que uma execução posterior numera acima de todo cursor que uma anterior possa ter entregue. Um cursor fora da faixa desta execução é tratado como ausente, e `dropped` conta só os eventos desta execução que o leitor perdeu.
- `ApiDependencies` ganha `secrets: Arc<dyn SecretPort>`, `permissions: Arc<dyn PermissionCheck>` e `mcp: Option<McpAccess { endpoint, user_credential }>`.

### Infrastructure

- `RandomSecrets`: 2 × UUID v4 (`getrandom`, CSPRNG do SO) em 64 caracteres hex. Só liga a feature `v4` do `uuid`, que já é dependência.
- Registro `mcp` (`mcp.json`, `schema_version` 1) `{ "user_token": "<64 hex>" }`, criado no primeiro start com o MCP ativo. Se estiver inválido, o MCP não sobe (com remediação: apagar `mcp.json`) e o Core segue.
- `config.json` ganha `mcp: { enabled: true, port: 47821 }` (`deny_unknown_fields`; porta `0` = efêmera, para testes, ou de 1024 a 65535).
- Process Manager: `environment` no modo pipes (`Command::envs`) e no pseudoconsole. Nele, um bloco UTF-16 com o ambiente herdado mais as variáveis, ordenado sem diferenciar maiúsculas e passado com `CREATE_UNICODE_ENVIRONMENT`. Nome com `=` ou NUL e valor com NUL são recusados.

### Presentation: `cortex-mcp` (crate novo)

- **Transporte:** só `POST /mcp`, nesta ordem de checagens:
  1. caminho (outro caminho → 404);
  2. método (`GET` → 405 com `Allow: POST`; os demais métodos → 405);
  3. `Host` precisa ser `127.0.0.1:<porta>` ou `localhost:<porta>` (contra DNS rebinding), senão 403;
  4. `Origin`, se presente, precisa ser `http(s)://127.0.0.1` ou `http(s)://localhost` (qualquer porta), senão 403;
  5. `Content-Type: application/json`, senão 415;
  6. corpo por `Content-Length` (ausente ou chunked → 411; acima de 1 MiB → 413);
  7. `Authorization: Bearer <credencial>` → `authenticate`, senão 401 com `WWW-Authenticate: Bearer`. Se o `authenticate` falhar por outro motivo (Core já `STOPPED`), a resposta é 503.

  Depois de autenticado: `Expect: 100-continue` recebe `100 Continue`; um corpo que termina antes do `Content-Length` → 400 (`mcp.incomplete_body`) e um que não chega a tempo → 408. Uma linha de requisição ou cabeçalho malformado → 400; cabeçalhos acima de 16 KiB → 431.

  Limites: cabeçalhos até 16 KiB, lidos em até 5 s; a requisição inteira e a resposta, em até 30 s cada; no máximo 32 conexões servidas. Com todas ocupadas, a conexão mais antiga **ainda não autenticada** cede a vaga ao recém-chegado (no máximo 32 saindo ao mesmo tempo). Assim, sockets ociosos, que não precisam de credencial, não deixam de fora um cliente que a tem. Só quando 32 chamadas autenticadas ocupam as vagas o próximo recebe 503 com `Retry-After: 1`. Uma thread por conexão; nenhum lock global envolve I/O ou chamada ao Core. A thread espera o peer em fatias de 100 ms, porque no Windows `shutdown` de outro thread não acorda uma leitura bloqueada.
- **JSON-RPC 2.0 / MCP:**
  - `initialize`: devolve a versão pedida se for `2025-11-25`, `2025-06-18` ou `2025-03-26`; senão, a mais nova. `capabilities: { tools: { listChanged: false } }` e `serverInfo: { name: "cortex", version }`.
  - `ping` responde; `tools/list` lista; `tools/call` executa.
  - Notificações e respostas do cliente → 202 sem corpo.
  - Erros JSON-RPC: método desconhecido → -32601; JSON inválido → -32700; envelope inválido ou lote → -32600; tool desconhecida → -32602.
  - Servidor sem sessão (sem `Mcp-Session-Id`): nada do contrato depende de estado por conexão.
- **Tools:** schema de entrada explícito com `additionalProperties: false`, validado por structs `serde` com `deny_unknown_fields` (`serde_path_to_error` aponta o campo). Os ids (`agent_id`, `project_id`) têm de 1 a 128 caracteres (`minLength`/`maxLength`), para que um id enorme não seja ecoado em erros e logs. O schema valida forma e tipo; regras de domínio (tamanho do nome, da mensagem, do config) continuam só no Core. Argumentos fora do schema também são recusados pelo Core (`CortexApi::reject_arguments` → `validation.invalid_arguments`), por isso o erro tem `correlation_id` e registro no log como qualquer outro. `annotations` (`readOnlyHint`, `destructiveHint`, `idempotentHint`) acompanham a classe.

  | Tool | Classe | Entrada | Resultado (`structuredContent`) |
  | --- | --- | --- | --- |
  | `list_projects` | read | `{}` | `{ projects: [{ project_id, name, root_path, created_at }] }` |
  | `list_agents` | read | `{}` | `{ agents: [Agent] }` |
  | `get_agent_status` | read | `{ agent_id }` | `{ agent: Agent }` |
  | `create_agent` | write | `{ display_name, project_id, runtime_id, config? }` | `{ agent: Agent }` (Agent `structured`, `CREATED`) |
  | `start_agent` | control | `{ agent_id }` | `{ agent: Agent }` |
  | `send_message` | write | `{ agent_id, message }` | `{ agent_id, delivered: true }` |
  | `stop_agent` | control | `{ agent_id }` | `{ agent: Agent }` |
  | `poll_agent_events` | read | `{ after? }` | `{ events: [{ seq, type, agent_id, at, from?, to?, reason?, failure_code? }], dropped, next_after }` |

  `Agent` = `{ agent_id, display_name, project_id, runtime_id, interaction, state, config, created_at, updated_at, last_failure? { code, message } }`. São DTOs do MCP montados pelos acessores públicos, nunca a serialização de persistência. Cada resultado vai em `structuredContent` e, como texto JSON, em `content[0]`, para clientes anteriores a 2025-06-18.
- **Erros de tool** (`isError: true`, `structuredContent: { error }`): `{ kind, code, message, remediation?, correlation_id, agent_id? }`, sem cadeia de causas (caminhos e detalhes do SO ficam no log, achados pelo `correlation_id`). O `kind` vem do mapeamento abaixo, na ordem: tabela de códigos primeiro, categoria depois.

  | `kind` | Origem |
  | --- | --- |
  | `invalid_argument` | schema da tool; demais erros da categoria usuário |
  | `not_found` | `agent.not_found`, `project.not_found`, `agent.runtime_not_registered` |
  | `state_conflict` | `agent.state_conflict`, `core.not_ready`, `resource.limit_reached` |
  | `unsupported` | `runtime.unsupported_in_terminal_mode`, `runtime.capability_missing` |
  | `authorization_error` | `permission.denied`, `auth.*` |
  | `runtime_error` | categoria integração |
  | `internal_error` | categoria interna |

### Lifecycle e composition root

```text
start_with: … config → log → [mcp.enabled] bind 127.0.0.1:port + token do usuário
            → CortexApi (mcp = Some só se o bind e o token deram certo) → recover → READY
            → McpServer::start (thread de accept) → log mcp.started {endpoint}
            (falha no bind/token/start → log mcp.start_failed, Core segue: I-L5)
shutdown:   mcp.stop_accepting (fecha o listener, encerra os sockets abertos)
            → DRAINING → stop_running_agents → STOPPED (espera os casos de uso em andamento, inclusive os do MCP)
            → mcp.join(5 s) (as threads só terminam de escrever num socket fechado) → mcp.stopped
            → libera a trava de instância
```

O MCP não cria processos nem timers e não segura subscription do bus: o feed é do Core. `RunningCore::mcp_endpoint()` expõe o endpoint efetivo, ou `None`.

## Como conectar um cliente

O token do usuário nasce desligado (revisão de 2026-10-30, abaixo). Ligue-o na tela MCP ("Local clients"), use **Copy token** e cole-o no cliente:

```powershell
$token = Get-Clipboard
claude mcp add --transport http cortex http://127.0.0.1:47821/mcp --header "Authorization: Bearer $token"
```

Para um Agent gerenciado usar o Cortex MCP, o projeto declara o servidor com as variáveis que o Cortex entrega à Session. O Claude Code expande `${VAR}` no `.mcp.json`:

```json
{ "mcpServers": { "cortex": { "type": "http", "url": "${CORTEX_MCP_URL}",
  "headers": { "Authorization": "Bearer ${CORTEX_MCP_TOKEN}" } } } }
```

## Catálogo de erros introduzido

| Código | Categoria | Quando |
| --- | --- | --- |
| `auth.credential_missing` | usuário | chamada sem credencial |
| `auth.credential_invalid` | usuário | credencial desconhecida ou de Session encerrada |
| `permission.denied` | usuário | o `PermissionCheck` negou a ação ao caller |
| `mcp.token_record_invalid` | usuário | `mcp.json` ilegível ou com token mal formado (o MCP não sobe) |
| `validation.invalid_arguments` | usuário | argumentos de tool fora do schema (`reject_arguments`) |
| `process.invalid_environment` | interna | variável que o SO não representa (nome vazio, com `=` ou NUL; valor com NUL) |
| `event.malformed_payload` | interna | evento de Agent sem os campos que o feed espera |

## Validação

- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace --exclude cortex-desktop` (385 testes; 3 ignorados que dependem do Claude Code real), `cargo check -p cortex-desktop` e `cargo test -p cortex-desktop` (21).
- Testes novos: matriz de permissão e `Secret::matches` (domínio); autenticação, credencial por Session (env, invalidação depois de stop, crash e restart), negação a Agent registrada, efeito igual ao do desktop, feed de eventos e throttle de recusas (aplicação); env real num processo em pipes e num ConPTY, bloco de ambiente e config `mcp` (infra); contrato de runtime repassando o env (adapter); 39 testes de unidade do `cortex-mcp`; 29 de integração HTTP no composition root (lifecycle, I-L5 com porta ocupada e token inválido, auth, Host/Origin, schemas, tools, cursor, concorrência, despejo de sockets ociosos, shutdown com chamada em andamento).
- **E2E na app real** (`cortex-desktop` com dados isolados e porta 47901):
  - Cliente cru, 26 verificações: 401/403/-32700/202/-32602, os erros `invalid_argument`/`not_found`/`state_conflict`, e create → start (Claude Code real) → send → resposta na saída do Agent → eventos → stop idempotente.
  - **Claude Code 2.1.289 como cliente MCP real**: `claude -p --mcp-config` (HTTP + Bearer) executou `list_projects → list_agents → create_agent → get_agent_status → start_agent → send_message → poll_agent_events → stop_agent` sem erro (CREATED → READY → STOPPED).
  - **Agent gerenciado chamando de volta**: um Agent Claude Code iniciado pelo Cortex, com o `.mcp.json` acima num projeto confiado, listou os Agents (leitura permitida) e recebeu `authorization_error` em `create_agent`. O log registra `permission.denied` com `caller agent:<id>`.
  - Fechamento pela janela: código 0, `core.draining → core.stopped → mcp.stopped`, nenhum `claude.exe` órfão, `processes.json` vazio, porta fechada. Nenhum token ou credencial no log nem no `processes.json`.

## Limitações e evolução

- **Acesso remoto:** o ADR 0010 estende este servidor com OAuth 2.1 e `mcp.public_url` para clientes como o ChatGPT atrás de um túnel. Sem `public_url`, tudo o que está descrito aqui continua valendo; com ela, o `Host` público é aceito e o `Origin` deixa de ser checado.

- Sem push: a ponte de eventos é por polling. SSE e `notifications/*` podem vir depois, sem mudar as tools.
- Sem tool de leitura da saída do Agent: `send_message` entrega, mas a resposta só aparece na UI (`agent_output`). É candidata natural à próxima versão do contrato.
- `interrupt` (S7, com a capability), `tasks.list` (S8), mensagens (S9) e o resto da tabela do Plan §40.3 ficam para as sessões donas.
- A autorização é a mínima: matriz caller × classe. Roles, escopos por projeto, quotas, rate limit, aprovação e audit log persistente são da S23 e da S24, e entram atrás da porta `PermissionCheck` e do `run_use_case_as`.
- ~~O token do usuário fica em texto no diretório de dados do usuário~~ (revisto em 2026-10-30, abaixo). Ele segue na configuração de cada cliente que o usa. A credencial de Session é visível a todo processo filho do runtime (escopo só leitura, do projeto do Agent).
- Porta fixa: dois Cortex com diretórios de dados diferentes e a mesma porta → o segundo fica sem MCP (logado). Os testes do desktop sobem o Core com o MCP desligado.
- Se o `McpServer::start` falhar depois do `READY` (falha ao criar a thread), as Sessions já recebem a URL de um endpoint que ninguém serve; é logado como `mcp.start_failed`.
- O Claude Code só aplica as permissões de `.claude/settings.json` (ex.: liberar `mcp__cortex__list_agents`) num projeto que o usuário já confiou; num projeto novo, um Agent em modo estruturado tem as tools do Cortex negadas pelo próprio CLI, antes de chegarem ao Cortex.
- Delegar a configuração do MCP ao CLI do runtime (`--mcp-config`) depende da capability `mcp` do adapter (S7/S18).

## Revisão de 2026-10-30 (auditoria de segurança, WIT-18)

Decisões do usuário sobre os achados de `Test-docs/SECURITY.md`:

- **Leitura de um Agent restrita ao próprio projeto (SEC-001).** `CortexApi::read_scope` dá o projeto de um caller `Agent`; `list_agents`, `get_agent_status`, `poll_agent_events`, `list_tasks`, `get_task_status` e `list_proposals` filtram por ele, e um objeto de outro projeto responde como não encontrado (sem vazar existência). Usuário, cliente OAuth e hook leem tudo. `list_projects` continua aberto, como neste ADR. **Revisão 2026-11-30 (WIT-57, ADR 0056):** `list_projects` também passou a devolver só o projeto do Agent.
- **Token do usuário opt-in, regenerável e selado (SEC-002, M5).** `mcp.json` passa ao schema 2: `{"local_token_enabled": bool, "user_token": "dpapi:<hex>"}`, selado com DPAPI do usuário atual (entropia própria). Nasce desligado; um registro do schema 1 mantém o valor e é migrado desligado. A tela MCP liga/desliga, copia (`reveal_local_token`, só pela janela) e regenera (o valor antigo morre na hora). `authenticate` só aceita o token ligado. DPAPI protege contra outra conta e cópia do diretório, não contra um processo do mesmo usuário: por isso o desligado por padrão. `mcp_oauth.json` também sela segredos de cliente e refresh tokens (schema 2; lê o 1 e sela no próximo save).
- Novos códigos: `mcp.disabled` (usuário: gerir o token com o MCP desligado), `mcp.token_not_sealed` e `mcp.oauth_not_sealed` (integração: DPAPI falhou).

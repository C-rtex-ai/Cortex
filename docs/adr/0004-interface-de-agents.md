# ADR 0004 — Interface de Agents (UI inicial)

- **Status:** aceito (Sessão 2 do usuário; TODO S2, subconjunto "Agents"; pendências na seção "Limitações e divergências")
- **Data:** 2026-10-04
- **Contexto:** a S4 entregou Start/Stop/Send/Output reais no Core. A UI ainda é um `index.html` estático e o host Tauri não expõe nenhum command. Esta sessão constrói a primeira tela funcional de **Agents**, usando `Cortex-layout/Cortex.dc.html` como referência visual (o nome "cortex-design" do pedido não existe no repositório; esse HTML é o design aprovado) e a skill `cortex:interface`. Plan §6.1 e §36–37: a UI é uma janela para o estado real do Core, sem regra de negócio e sem estados próprios.

## Decisões (confirmadas com o usuário)

1. **Toolchain:** Vite + React + TypeScript + Vitest (Testing Library, jsdom), npm. Fontes Inter e JetBrains Mono empacotadas via `@fontsource/*` (sem rede em runtime). Nenhuma biblioteca de UI/CSS. O build sai em `apps/desktop/ui/dist` (`frontendDist = ../ui/dist`); sem `tauri-cli`.
2. **Tipos IPC escritos à mão** (ADR 0001 §1 deixou a decisão para a S2): DTOs `serde` no host Tauri (Presentation) e tipos TypeScript em `ui/src/api/types.ts`. Os DTOs são construídos pelos acessores públicos de `cortex-application`, não pela serialização de persistência do Domain: o formato de IPC não fica acoplado ao do `agents.json`. Um teste no host fixa o JSON.
3. **Composição:** sidebar + grid de cards do design; o slot do painel direito do design (Orchestrator, que só existe na S8) vira o **console do Agent selecionado** (estado, ações, saída, erro, entrada). Não há Orchestrator na tela.
4. **Saída:** `agent_output(after)` por cursor, lida pela UI só enquanto o Agent selecionado está `STARTING/READY/STOPPING` e a janela visível (≈500 ms), mais uma leitura ao selecionar e uma ao sair desses estados. Não existe push de saída no Core (ADR 0003: `agent.output` fora do Event Bus) e nenhum mecanismo novo foi criado. Estados `agent.*` chegam por evento, sem polling.

## Fronteiras

```text
React (ui/src)  ──invoke / listen──►  host Tauri (commands + DTO + ponte de eventos)  ──►  CortexApi  ──►  Core
```

- A UI só importa `@tauri-apps/api` em **um** arquivo (`ui/src/api/tauriClient.ts`); o resto depende da interface `CortexClient`.
- O host não contém regra de negócio: cada command é uma chamada de `CortexApi` mais a conversão do resultado em DTO. Comandos que bloqueiam (`start_agent` espera até 60 s o `READY`; `stop_agent`; `send_to_agent`) rodam em `spawn_blocking`, nunca na thread principal.
- O estado do Agent exibido é sempre o último snapshot devolvido pelo Core (comando ou `get_agent` disparado por evento), descartando snapshots com `updated_at` mais antigo que o já exibido. A UI não tem máquina de estados própria; só deriva **quais botões** o estado permite (Plan §37.2).

## Contrato IPC

Campos JSON em `snake_case`. Argumentos de `invoke` seguem a convenção do Tauri (`agent_id` no Rust = `agentId` no JS). Falha de command = a promessa do `invoke` é rejeitada com um `ErrorDto`.

### Tipos

```text
ErrorDto      { code, category: "user"|"integration"|"internal", message, remediation: string|null,
                causes: string[], correlation_id }
CoreStatusDto { version, phase: "STARTING"|"READY"|"DRAINING"|"STOPPED"|null, startup_error: ErrorDto|null }
ProjectDto    { project_id, name, root_path, created_at /* RFC 3339 */ }
AgentDto      { agent_id, display_name, project_id, runtime_id, config: {[key]: string},
                state: "CREATED"|"STARTING"|"READY"|"STOPPING"|"STOPPED"|"FAILED"|"CRASHED",
                created_at, updated_at, last_failure: { code, message }|null }
OutputLineDto { seq: number, stream: "stdout"|"stderr", text }
OutputSliceDto{ lines: OutputLineDto[], dropped: number }
CortexEventDto{ event_type, timestamp, correlation_id, payload: object }
```

### Commands

| Command | Argumentos (`invoke`) | Resultado |
| --- | --- | --- |
| `core_status` | — | `CoreStatusDto` (nunca falha; com o Core indisponível: `phase: null`, `startup_error` preenchido) |
| `list_projects` | — | `ProjectDto[]` |
| `create_project` | `{ request: { name, root_path } }` | `ProjectDto` |
| `list_agents` | — | `AgentDto[]` (ordem de criação) |
| `get_agent` | `{ agentId }` | `AgentDto` |
| `create_agent` | `{ request: { display_name, project_id, runtime_id, config } }` | `AgentDto` (`CREATED`; nada é iniciado) |
| `start_agent` | `{ agentId }` | `AgentDto` (só retorna em `READY` ou falha) |
| `stop_agent` | `{ agentId }` | `AgentDto` |
| `send_to_agent` | `{ agentId, input }` | `null` |
| `agent_output` | `{ agentId, after: number\|null }` | `OutputSliceDto` |

Com o Core que não subiu, todo command exceto `core_status` rejeita com o `startup_error`.

### Evento

Nome Tauri: `cortex://event`, payload `CortexEventDto`. O host encaminha só `agent.created`, `agent.state_changed` e `agent.removed` (os eventos por estado, como `agent.ready`, duplicam `agent.state_changed`). Payload de `agent.state_changed`: `{ agent_id, from, to, reason, failure_code? }`. O assinante roda dentro do command que publicou: deve apenas emitir o evento do Tauri, sem chamar o Core.

### Runtime

O Core ainda não lista runtimes (a `RuntimeRegistryPort` só responde `is_registered`; a lista vem com a 7.6). A UI tem **um** catálogo (`ui/src/runtimes.ts`: `claude-code` → "Claude Code") usado pelo formulário e pelos rótulos; um `runtime_id` desconhecido aparece com o próprio id. A config do Agent aceita só `model` (ADR 0003); o formulário envia `config: {}` ou `{model}`.

## Estados e ações (Plan §37.2)

| Ação | Habilitada quando | Observação |
| --- | --- | --- |
| Start | `CREATED`, `STOPPED`, `FAILED`, `CRASHED` | |
| Stop | `STARTING`, `READY` | Core aceita stop durante o start |
| Enviar | `READY` | |

Enquanto um comando do Agent está em voo na UI, Start/Stop/Send do Agent ficam desabilitados. Nunca se simula sucesso: o estado exibido só muda por snapshot do Core. `agent.state_conflict` aparece com a mensagem e a remediação do Core, como aviso (não como falha do Agent); os demais erros, como erro com `code` e `correlation_id`.

## Como executar

```bash
cd apps/desktop/ui && npm ci && npm run build
cargo run -p cortex-desktop
```

O `frontendDist` precisa existir para compilar o host; sem `npm run build` o `cargo` recusa o crate `cortex-desktop`.

## Implementação

- **Host** (`apps/desktop/src-tauri`): `dto.rs` (DTOs e `ErrorDto` com a cadeia de causas), `commands.rs` (os 10 commands; todos `async`, e as chamadas ao Core em `spawn_blocking`), `state.rs` (`CoreState`: Core no ar ou o erro de startup), `events.rs` (ponte do Event Bus para `cortex://event`), `capabilities/default.json` (só `core:event:allow-listen` e `allow-unlisten`). Quando o Core não sobe, a janela abre mesmo assim, o erro aparece na UI e o processo termina com código 1.
- **UI** (`apps/desktop/ui`): `src/api` (contrato + único ponto que importa `@tauri-apps/api`), `src/state` (reducer, provider, leitura de saída por cursor), `src/components` (CSS Modules sobre `styles/tokens.css`), `src/agentActions.ts` (estado → ações permitidas), `src/runtimes.ts`.
- **Estado do Agent na UI** = último snapshot do Core. Os eventos só disparam `get_agent`; o snapshot mais antigo que o exibido é descartado.
- **Stop durante o start:** a UI permite `Stop` enquanto o `start_agent` está em voo (é como se cancela um start que trava; o Core o aceita, ADR 0003). O `start` interrompido retorna `agent.state_conflict`, exibido como aviso.

## Validação (app real, Claude Code real)

Janela do WebView2 conduzida por CDP, com `CORTEX_DATA_DIR` isolado: criar Project e Agent (`model: haiku`) pelo dialog; erro inline do Core com pasta inexistente (`project.invalid_root`); `Start` → `STARTING` → `READY` (~3 s); instrução enviada → saída `pong` no console; `Stop` → `STOPPING` → `STOPPED`; novo `Start`; `claude.exe` encerrado por fora → `CRASHED` com `runtime.exited_unexpectedly` no card e no console, `Start` reabilitado; fechar a janela com o Agent `READY` → código 0 e nenhum `claude.exe` remanescente; `config.json` inválido → a janela mostra `config.invalid` com campo e correção, código de saída 1. Testes: `cargo test --workspace` (195 passam, 2 ignorados que usam o CLI real) e, em `apps/desktop/ui`, `npm run typecheck` e `npm test` (121). O build do host precisa do `ui/dist`.

## Limitações e divergências

- **Saída sem push:** a UI lê `agent_output(after)` a cada ~500 ms enquanto o Agent selecionado está `STARTING/READY/STOPPING` e a janela visível. Quando o Core ganhar um sinal de saída nova, a leitura passa a ser por evento. O buffer de saída é do Agent e sobrevive à Session: depois de um restart, as linhas antigas continuam no console.
- **Runtime sem listagem:** `ui/src/runtimes.ts` é o único lugar que conhece `claude-code`; some com a 7.6 (registry listável). Só `model` é configurável (ADR 0003).
- **Layout (diferenças em relação a `Cortex.dc.html`):** o painel direito é o console do Agent, não o Orchestrator (S8). O card não tem mini-terminal, `step n/m` nem barra de progresso global (sem fonte real), e o verso mostra só campos reais (sem `Pause/Edit/Terminal`). O rodapé da sidebar mostra o estado do Core (fase e versão), sem `WORKSPACE` nem account menu. Os 11 itens da sidebar existem; só `Agents` está habilitado.
- **Start bloqueia no Core** até `READY` (até 60 s); a UI mostra `STARTING` por evento, não por polling.
- **Sem Restart, Remove, Processes nem `pid`** (S5). A tabela de ações da 5.6 foi entregue em parte aqui (Start, Stop, saída e entrada); falta o resto.
- Capability: `allow-listen`/`allow-unlisten` em vez de `core:event:default` (que também libera `emit`). `ipc.task_failed` e `ipc.event_not_delivered` são códigos do host; o primeiro vai sem `correlation_id` (a UI o omite).

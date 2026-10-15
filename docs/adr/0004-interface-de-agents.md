# ADR 0004 — Interface de Agents (UI inicial)

- **Status:** aceito (Sessão 2 do usuário; TODO S2; a seção "Decisões" foi revista no fechamento da S2, item 3 e 4, com o usuário; divergências na seção "Limitações e divergências")
- **Data:** 2026-10-04
- **Contexto:** a S4 entregou Start/Stop/Send/Output reais no Core. A UI ainda é um `index.html` estático e o host Tauri não expõe nenhum command. Esta sessão constrói a primeira tela funcional de **Agents**, usando `Cortex-layout/Cortex.dc.html` como referência visual (o nome "cortex-design" do pedido não existe no repositório; esse HTML é o design aprovado) e a skill `cortex:interface`. Plan §6.1 e §36–37: a UI é uma janela para o estado real do Core, sem regra de negócio e sem estados próprios.

## Decisões (confirmadas com o usuário)

1. **Toolchain:** Vite + React + TypeScript + Vitest (Testing Library, jsdom), npm. Fontes Inter e JetBrains Mono empacotadas via `@fontsource/*` (sem rede em runtime). Nenhuma biblioteca de UI/CSS. O build sai em `apps/desktop/ui/dist` (`frontendDist = ../ui/dist`); sem `tauri-cli`.
2. **Tipos IPC escritos à mão** (ADR 0001 §1 deixou a decisão para a S2): DTOs `serde` no host Tauri (Presentation) e tipos TypeScript em `ui/src/api/types.ts`. Os DTOs são construídos pelos acessores públicos de `cortex-application`, não pela serialização de persistência do Domain: o formato de IPC não fica acoplado ao do `agents.json`. Um teste no host fixa o JSON.
3. **Composição (revista no fechamento da S2, decidida com o usuário):** sidebar + grid de cards do design e o painel direito do design (`clamp(280px,26vw,360px)`, `#151816`, aberto por padrão). O painel mostra por padrão o **Orchestrator** e, na aba **Console** do cabeçalho de 40px (estilo de aba do design: 12px, selecionada `#F2F3F2` com `inset 0 -2px 0 #3B7055`), o **console do Agent selecionado** (estado, Start/Stop/Restart, saída, erro, entrada). A aba escolhida e a visibilidade persistem ao trocar de tela; selecionar um Agent não troca de aba. O botão secundário do header (`Hide/Show orchestrator` ou `Hide/Show console`, conforme a aba ativa) oculta e mostra o painel. Como o Core não tem Orchestrator até a S8, a aba mostra o status `unavailable` (ponto `#686D69`, nunca `ready`), um *empty state* honesto no lugar da lista de mensagens e o rodapé do design (`context: <nome> (<id curto>)` do Agent selecionado, ou `context: workspace`; textarea e `Send` desabilitados). Nenhuma mensagem nem resposta é simulada.
4. **Rodapé da sidebar (decidido com o usuário):** `WORKSPACE` é o **diretório de dados que o Core informa** (não o `~/cortex/default` do protótipo); o estado do Core (ponto, fase e versão) fica compacto na mesma linha do rótulo (TODO 2.2). O *account menu* é só estrutura: avatar, nome e segunda linha são `—` e os três itens (`Account settings`, `Switch account`, `Sign out`) ficam desabilitados com `title="Not available yet"`; abre por clique ou teclado e fecha por clique fora, `Esc` ou saída do foco. Não existe conta no Core.
5. **Saída:** `agent_output(after)` por cursor, lida pelo console só com a aba Console aberta, enquanto o Agent selecionado está `STARTING/READY/STOPPING` e a janela visível (≈500 ms), mais uma leitura ao selecionar e uma ao sair desses estados. Não existe push de saída no Core (ADR 0003: `agent.output` fora do Event Bus) e nenhum mecanismo novo foi criado. Estados `agent.*` chegam por evento, sem polling.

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
CoreStatusDto { version, phase: "STARTING"|"READY"|"DRAINING"|"STOPPED"|null, startup_error: ErrorDto|null,
                data_dir: string|null, data_dir_display: string|null }
ProjectDto    { project_id, name, root_path, created_at /* RFC 3339 */ }
AgentDto      { agent_id, display_name, project_id, runtime_id, config: {[key]: string},
                interaction: "structured"|"terminal" /* desde a S5.1, ADR 0006 */,
                state: "CREATED"|"STARTING"|"READY"|"STOPPING"|"STOPPED"|"FAILED"|"CRASHED",
                created_at, updated_at, last_failure: { code, message }|null }
OutputLineDto { seq: number, stream: "stdout"|"stderr", text }
OutputSliceDto{ lines: OutputLineDto[], dropped: number }
CortexEventDto{ event_type, timestamp, correlation_id, payload: object }
```

### Commands

| Command | Argumentos (`invoke`) | Resultado |
| --- | --- | --- |
| `core_status` | — | `CoreStatusDto` (nunca falha; com o Core indisponível: `phase: null`, `startup_error` preenchido, `data_dir` e `data_dir_display` `null`) |
| `list_projects` | — | `ProjectDto[]` |
| `create_project` | `{ request: { name, root_path } }` | `ProjectDto` |
| `list_agents` | — | `AgentDto[]` (ordem de criação) |
| `get_agent` | `{ agentId }` | `AgentDto` |
| `create_agent` | `{ request: { display_name, project_id, runtime_id, config, interaction? } }` (`interaction` ausente = `structured`, ADR 0006) | `AgentDto` (`CREATED`; nada é iniciado) |
| `start_agent` | `{ agentId }` | `AgentDto` (só retorna em `READY` ou falha) |
| `stop_agent` | `{ agentId }` | `AgentDto` |
| `send_to_agent` | `{ agentId, input }` | `null` |
| `agent_output` | `{ agentId, after: number\|null }` | `OutputSliceDto` |
| `agent_terminal`, `read_terminal`, `write_terminal`, `resize_terminal` | desde a S5.1, ADR 0006, "Contrato IPC" | terminal interativo do Agent em modo `terminal` |

Com o Core que não subiu, todo command exceto `core_status` rejeita com o `startup_error`.

`data_dir` é o diretório de dados que o Core resolveu e possui (`RunningCore::data_dir()`: opção explícita, `CORTEX_DATA_DIR` ou o padrão por usuário), em caminho absoluto. `data_dir_display` é a mesma string com o diretório do usuário (`USERPROFILE`, ou `HOME` onde não existir) escrito como `~`, só para exibição e calculada no host; a UI mostra essa forma e deixa o caminho completo no `title`, ou `—` quando vier `null`.

### Evento

Nome Tauri: `cortex://event`, payload `CortexEventDto`. O host encaminha `agent.created`, `agent.state_changed` e `agent.removed` (os eventos por estado, como `agent.ready`, duplicam `agent.state_changed`) e, desde a S5, `process.started/exited/crashed/killed` (ADR 0005, "UI (5.6)"). Payload de `agent.state_changed`: `{ agent_id, from, to, reason, failure_code? }`. O assinante roda dentro do command que publicou: deve apenas emitir o evento do Tauri, sem chamar o Core.

### Runtime

O Core ainda não lista runtimes (a `RuntimeRegistryPort` só responde `is_registered`; a lista vem com a 7.6). A UI tem **um** catálogo (`ui/src/runtimes.ts`: `claude-code` → "Claude Code") usado pelo formulário e pelos rótulos; um `runtime_id` desconhecido aparece com o próprio id. A config do Agent aceita só `model` (ADR 0003); o formulário envia `config: {}` ou `{model}`.

## Estados e ações (Plan §37.2)

| Ação | Habilitada quando | Observação |
| --- | --- | --- |
| Start | `CREATED`, `STOPPED`, `FAILED`, `CRASHED` | |
| Stop | `STARTING`, `READY` | Core aceita stop durante o start |
| Restart | `READY`, `STOPPED`, `FAILED`, `CRASHED` | Desde a S5 (ADR 0005) |
| Enviar | `READY` | |

Enquanto um comando do Agent está em voo na UI, Start/Stop/Send do Agent ficam desabilitados. Nunca se simula sucesso: o estado exibido só muda por snapshot do Core. `agent.state_conflict` aparece com a mensagem e a remediação do Core, como aviso (não como falha do Agent); os demais erros, como erro com `code` e `correlation_id`.

## Como executar

```bash
cd apps/desktop/ui && npm ci && npm run build
cargo run -p cortex-desktop
```

O `frontendDist` precisa existir para compilar o host; sem `npm run build` o `cargo` recusa o crate `cortex-desktop`.

## Implementação

- **Host** (`apps/desktop/src-tauri`): `dto.rs` (DTOs e `ErrorDto` com a cadeia de causas), `commands.rs` (os 10 commands desta sessão, 12 desde a S5 com `restart_agent` e `list_processes`, 16 desde a S5.1 com os quatro do terminal; todos `async`, e as chamadas ao Core em `spawn_blocking`), `state.rs` (`CoreState`: Core no ar ou o erro de startup), `events.rs` (ponte do Event Bus para `cortex://event`), `capabilities/default.json` (só `core:event:allow-listen` e `allow-unlisten`), `tauri.conf.json` (CSP `default-src 'self'; style-src 'self' 'unsafe-inline'; connect-src ipc: http://ipc.localhost`; o `style-src` veio com o xterm, ADR 0006). Quando o Core não sobe, a janela abre mesmo assim, o erro aparece na UI e o processo termina com código 1.
- **UI** (`apps/desktop/ui`): `src/api` (contrato + único ponto que importa `@tauri-apps/api`), `src/state` (reducer, provider, leitura de saída por cursor), `src/components` (CSS Modules sobre `styles/tokens.css`; `SidePanel` com as abas, `OrchestratorPanel`, `AgentConsole`, `Composer` compartilhado, `AccountMenu`), `src/agentActions.ts` (estado → ações permitidas), `src/runtimes.ts`, `src/notAvailable.ts` (o `title` dos elementos inertes).
- **Estado do Agent na UI** = último snapshot do Core. Os eventos só disparam `get_agent`; o snapshot mais antigo que o exibido é descartado.
- **Stop durante o start:** a UI permite `Stop` enquanto o `start_agent` está em voo (é como se cancela um start que trava; o Core o aceita, ADR 0003). O `start` interrompido retorna `agent.state_conflict`, exibido como aviso.

## Validação (app real, Claude Code real)

Janela do WebView2 conduzida por CDP, com `CORTEX_DATA_DIR` isolado: criar Project e Agent (`model: haiku`) pelo dialog; erro inline do Core com pasta inexistente (`project.invalid_root`); `Start` → `STARTING` → `READY` (~3 s); instrução enviada → saída `pong` no console; `Stop` → `STOPPING` → `STOPPED`; novo `Start`; `claude.exe` encerrado por fora → `CRASHED` com `runtime.exited_unexpectedly` no card e no console, `Start` reabilitado; fechar a janela com o Agent `READY` → código 0 e nenhum `claude.exe` remanescente; `config.json` inválido → a janela mostra `config.invalid` com campo e correção, código de saída 1. Testes: `cargo test --workspace` (195 passam, 2 ignorados que usam o CLI real) e, em `apps/desktop/ui`, `npm run typecheck` e `npm test` (121). O build do host precisa do `ui/dist`.

## Limitações e divergências

- **Saída sem push:** a UI lê `agent_output(after)` a cada ~500 ms enquanto o Agent selecionado está `STARTING/READY/STOPPING` e a janela visível (e, desde a S5, a cada ~1 s por card vivo, para o mini-terminal). Quando o Core ganhar um sinal de saída nova, a leitura passa a ser por evento. O buffer de saída é do Agent e sobrevive à Session: depois de um restart, as linhas antigas continuam no console.
- **Runtime sem listagem:** `ui/src/runtimes.ts` é o único lugar que conhece `claude-code`; some com a 7.6 (registry listável). Só `model` é configurável (ADR 0003).
- **Layout (diferenças em relação a `Cortex.dc.html`, todas por falta de fonte no Core ou decisão com o usuário):** estrutura, medidas, tokens e tipografia seguem o HTML (conferidos lado a lado a 1280x800: sidebar, header, busca, card frente e verso, rodapé, popover e painel direito têm as mesmas caixas). O painel direito é o Orchestrator (indisponível até a S8) com a aba Console do Agent; as abas são a única adição ao design. Sem fonte real, ficam visíveis e inertes: o rótulo de progresso global (`—`) e a barra de 3px vazia na busca de Agents; `step —` e a barra vazia no card; o mini-terminal só mostra a saída real do Agent; a linha de tarefa do card carrega `<ESTADO> · <runtime> · <projeto>` em vez da tarefa; o verso mostra só campos reais (`Pause/Edit` desabilitados) e `Stop` fica habilitado em `STARTING`. O botão primário é `New agent` (e `Refresh` em Processes); o dialog segue chamando-se `Add agent`. O ponto de estado do card tem o estado no `title` e no nome acessível. Nada do conteúdo de exemplo do HTML (agents, PIDs, mensagens, `operator`, `local / admin`, `~/cortex/default`) aparece. Os 11 itens da sidebar existem; `Agents` e, desde a S5, `Processes` estão habilitados. O mini-terminal da frente do card (saída estruturada) e o verso com `pid` e `Start/Stop/Restart` vieram com a 5.6 (ADR 0005, "UI (5.6)"); desde a S5.1, num Agent em modo `terminal` o mesmo slot é o terminal real (xterm) e o verso ganhou a linha `interaction` (ADR 0006). Desde a revisão de 2026-10-11 do ADR 0006, o `Edit` do verso fica habilitado com o Agent sem Session viva (troca o modo) e a linha de tarefa termina com o modo (`<ESTADO> · <runtime> · <projeto> · <modo>`).
- **Console fora da aba padrão:** a leitura de saída do console (~500 ms) só roda com a aba Console aberta; o rascunho de instrução de cada Agent é guardado pelo painel direito: sobrevive à troca de aba e se perde só ao ocultar o painel (como antes). Os mini-terminais dos cards seguem lendo sozinhos (~1 s).
- **Start bloqueia no Core** até `READY` (até 60 s); a UI mostra `STARTING` por evento, não por polling.
- **Sem Remove.** Restart, a tela Processes e o `pid` vieram com a 5.6: a tabela "Estados e ações" ganhou a linha Restart (`READY`, `STOPPED`, `FAILED`, `CRASHED`) e o host também encaminha `process.started/exited/crashed/killed` (ADR 0005, "UI (5.6)").
- Capability: `allow-listen`/`allow-unlisten` em vez de `core:event:default` (que também libera `emit`). `ipc.task_failed` e `ipc.event_not_delivered` são códigos do host; o primeiro vai sem `correlation_id` (a UI o omite).

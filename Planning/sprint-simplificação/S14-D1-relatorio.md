# S14 · Dia 1 — Relatório da auditoria de interface e funcionalidades

Data: 2026-11-18. Branch `feat/skills-yolo-snapshots-colab` sobre `36afc5f`, com trabalho não commitado de outras sessões na
árvore. Esta sessão não alterou código do produto: só criou os arquivos listados na seção 9.

Convenções. **[Confirmado]** tem evidência reproduzível (teste, execução ou leitura de código citada). **[Desconhecido]** não
foi verificado e diz por quê. **[Decisão]** é escolha de produto, não defeito.

## 0. Resumo

1. A navegação atual não tem as áreas Context, Resources, Events e Tools: elas eram itens desabilitados e saíram no WIT-25
   (`docs/ux-audit.md` seção 4). O prompt do dia parte de um mapa que já não existe. O que existe é: 6 itens na barra
   lateral, a engrenagem de Settings com uma segunda barra de 6 itens, e o painel Console à direita.
2. Das 13 áreas pedidas, 9 têm tela (Agents, Tasks, Approvals, Processes, Runtimes, MCP, Skills, Behaviours, Hooks). Context só
   existe como Projects. Resources, Events e Tools não têm superfície alguma. Projects e Apps têm tela e não estavam na lista.
3. Defeitos confirmados: o botão primário do cabeçalho (New agent, New task) fica cortado em 1280×800 com o Console aberto;
   3 testes de redimensionar o card falham por um botão que não existe mais; `Copy token` do MCP entrega o token com o
   token de usuário desligado; a documentação do usuário ainda lista os 4 itens desabilitados.
4. O fluxo projeto → tarefa → agente → execução → revisão funciona até "tarefa criada e esperando agente" com evidência real.
   Execução e revisão de resultado **não** foram confirmadas ao vivo (exigiriam uma chamada de modelo); só por testes.
5. A hipótese de agrupamento se sustenta com 4 ajustes (seção 6): Projects entra em Workspace, Events e Tools e Resources
   não têm o que agrupar, Permissions hoje está em Settings, Apps não tem lugar na hipótese.
6. Há 5 comandos do Core sem consumidor na UI (propostas de plano) e um conceito de "conversa" que a UI não alcança mais.

## 1. Escopo, método e ressalvas

Inspecionado, nesta ordem: `CLAUDE.md` do repositório (sem `AGENTS.md`), estrutura, estado Git, `docs/ux-audit.md`,
`docs/user-guide.md`, ADR 0039, `Planning/sprint-simplificação/`, os pontos de entrada da UI (`App.tsx`, `Shell.tsx`,
`Sidebar.tsx`, `SettingsNav.tsx`), os comandos Tauri (`main.rs`), `tauriClient.ts`, os providers e as telas.

Execução real: uma **cópia** de `target/debug/cortex-desktop.exe` (compilada às 13:25 de hoje) rodou duas vezes, com dados,
perfil do WebView2 e `LOCALAPPDATA` isolados, sem rede para a página (proxy recusando tudo) e dirigida por CDP. Nenhum agente
foi iniciado: nenhuma chamada de modelo. Código dos scripts e logs em `evidence-d1/`.

Ressalvas que afetam a leitura:

- **A árvore estava em movimento.** Outra sessão (WIT-36) editava os mesmos arquivos. O `.exe` é anterior a parte dessas
  edições: ele não tem o comando `get_yolo`, que existe no código (`invoke("get_yolo")` respondeu `Command get_yolo not found`).
  O cabeçalho com os indicadores de uso ("Claude Code Unavailable", "Codex Monthly 100%") vem de trabalho **não commitado**
  (monitor de uso, ADR 0042); ele não existe no `HEAD`.
- O diretório de dados isolado foi dado por `LOCALAPPDATA`. Com `CORTEX_DATA_DIR` a ativação beta falha com
  `beta.not_saved` ("Cortex has no data directory to keep it in") porque o armazenamento fica ao lado do histórico de
  workspaces. **[Desconhecido]** se isso afeta alguém além de testes e desenvolvimento.
- Projeto e agente de teste foram criados por IPC (`create_project`, `create_agent`), porque `Connect folder…` abre um seletor
  nativo que o CDP não alcança.

## 2. Verificações executadas

| Verificação | Onde | Resultado |
| --- | --- | --- |
| `tsc --noEmit` na UI | árvore de trabalho, 13:37 | sem erros |
| `vitest run` na UI | árvore de trabalho, 13:37 | 66 arquivos, 1123 testes: 1120 passam, **3 falham** (`agentCardResize.test.tsx`) |
| Execução real, passagem 1 (dados novos) | cópia do `.exe` 13:25 | 6 itens da barra lateral e 6 da Configuration abertos; projeto, agente e tarefa automática criados |
| Execução real, passagem 2 (projeto semeado: `package.json`, `CLAUDE.md`, git) | idem | Projects com repositório, stack e arquivos de instrução; Settings inteiro; menu de contexto do card; eventos recebidos |
| Registro de comandos × `tauriClient.ts` | leitura | 102 registrados, 97 chamados pela UI; 5 sem consumidor |
| Testes Rust (`cortex-domain`, `-application`, `-infrastructure`, lib) | **só** numa cópia fora do repositório (ver seção 10) | passam: 520, 544, 398 |
| Suítes Rust na árvore real | não executadas | ver seção 7 |

Evidência bruta: `evidence-d1/run1-output.txt`, `run2-output.txt`, `baseline-vitest-13h37.txt`, `shots/*.png`.

## 3. Inventário de entradas, rotas e dependências

Não há roteador nem URL: a navegação é o estado `screen` do `Shell` (tipo `Screen` em `Sidebar.tsx`, 12 valores).

### 3.1 Destinos

| Entrada | `Screen` | Componente | Cabeçalho (ações) |
| --- | --- | --- | --- |
| Barra lateral › Agents | `agents` | `AgentGrid`, `AgentCard` | busca; **New agent**; Resume guide |
| Tasks | `tasks` | `TaskTable` | Refresh; **New task** |
| Approvals (badge) | `approvals` | `ApprovalsView` | nenhuma |
| Processes | `processes` | `ProcessTable` | busca; Refresh |
| Runtimes | `runtimes` | `RuntimesView` | Check again |
| Apps | `apps` | `AppsView` | nenhuma |
| Engrenagem › General | `settings` | `SettingsView` | nenhuma |
| Configuration › MCP (badge) | `mcp` | `McpView` | Refresh |
| Skills | `skills` | `SkillsView` | Rescan |
| Hooks | `hooks` | `HooksView` | Refresh |
| Behaviours | `behaviours` | `BehavioursView` | Refresh |
| Projects | `projects` | `ProjectsView` | Look again; **Connect folder…** |
| (sobreposição) | — | `GettingStarted`, `CliTour`, `Tour` | abertas por estado, não por `Screen` |

Painel direito (`SidePanel`, botão "Hide console"): `AgentConsole` do agente selecionado, com `ConsoleTasks` (objetivos
RUNNING/PAUSED) e o `Composer`. Diálogos: `AddAgentDialog`, `EditAgentDialog`, `RemoveAgentDialog`, `NewTaskDialog`,
`SwitchWorkspaceDialog`, `FeedbackDialog`, `ThemeDialog`, `ConfirmDialog`, `RestoreSnapshotDialog` (WIP).

### 3.2 Caminhos que mudam de tela por dentro (o que quebra se uma tela mudar de lugar)

- `runFix` (`Shell.tsx`): `open-runtimes` → Runtimes, `open-mcp` → MCP, demais → Processes. Chamado por `FirstRunChecklist`,
  `NewTaskDialog` ("Open Runtimes") e pelas notas de erro (`plainError.ts`, `FixId`).
- `Notices` → Approvals (botão Review). `Tour` e `GettingStarted` chamam `navigate`/`guideAction`.
- A primeira execução abre sozinha Getting started + CliTour, ou Runtimes se os CLIs nunca foram configurados
  (`startup` em `Shell.tsx`). Observado na passagem 1: o guia abriu com a entrevista na pergunta 1 de 3.
- Atributos `data-tour` na barra lateral e em `SettingsNav` alimentam o `Tour`.

### 3.3 Dados por tela (providers → comandos IPC)

| Tela | Provider | Comandos usados |
| --- | --- | --- |
| Agents | `AgentsProvider` | `list_agents`, `create_agent`, `start/stop/restart/pause/resume/remove_agent`, `update_agent_config`, `list_runtimes`, `list_runtime_models`, `agent_output`, terminal (`agent_terminal`, `read/write/resize_terminal`), `send_to_agent` |
| Tasks | `TasksProvider` | `list_objectives`, `create_objective`, `cancel/approve/retry/reassign_task`, `cancel/pause/resume_objective`, `list_conversations`, `create_conversation` |
| Approvals | `SettingsProvider` | `list_approvals`, `decide_approval` |
| Processes | `ProcessesProvider` | `list_processes` |
| Runtimes | `RuntimeSetupProvider` | `runtime_setup`, `check_runtime_setup`, `install_runtimes`, `cancel_runtime_install`, `finish_runtime_setup` |
| MCP | `McpProvider` + `McpView` | `list_pending_authorizations`, `decide_authorization`, `list_mcp_clients`, `revoke_mcp_client`, `local_token_status`, `set_local_token_enabled`, `reveal_local_token`, `regenerate_local_token` |
| Skills | `SkillsProvider` | `list_skills`, `set_skill_enabled` |
| Hooks / Behaviours | `HooksProvider` / `BehavioursProvider` | `list_hooks` / `list_behaviors` (só leitura) |
| Projects | `ProjectsProvider`, `GitHubProvider` | `inspect_project`, `set_project_instruction`, `remove_project`, seletor de pasta, `github_*`, `repository_*` |
| Settings | `SettingsProvider`, `AccountProvider` | `get/update_settings`, `get/update_preferences`, `get/set_yolo`, `sign_in`…, `open_logs_folder` |

### 3.4 Eventos do Core

`events.rs` encaminha ~40 tipos (`agent.*`, `process.*`, `task.*`, `objective.*`, `approval.*`, `settings.changed`, `mcp.*`,
`hook.*`, `collaboration.*`, `message.*`, `delegation.*`, `verification.*`, `handoff.published`). **[Confirmado]** cada família
tem consumo em algum provider e o consumo é sempre "reler a lista". Na passagem 2, criar uma tarefa produziu
`task.created` e `task.ready`. Não há tela de eventos nem histórico.

### 3.5 Testes por área (UI, `apps/desktop/ui/src/test/`)

Agents: `agentGrid`, `agentStart`, `agentWork`, `agentsStore`, `agentsReducer`, `agentCardResize` (falha), `agentConsole`,
`addAgentDialog`, `editAgentDialog`, `removeAgent`, `restart`, `contextMenu`, `miniTerminal`, `terminalView`,
`orchestratorRole`. Tasks: `tasks`, `firstTask`, `operation`, `repositoryPanel`. Approvals: `approvals`, `policies`, `yolo` (WIP).
Processes: `processes`. Runtimes: `runtimes`, `firstRunChecklist`, `cliTour`. MCP: `mcp`. Skills: `skills`, `slashSkills` (WIP).
Projects/GitHub: `projects`, `github`. Navegação: `navigation`, `sidebar`, `settingsNav`, `headerActions`, `tour`,
`gettingStarted`. **Hooks e Behaviours não têm teste de tela próprio**: só aparecem nos testes de navegação e de políticas.
Testes que citam "Runtimes" (risco se a tela mudar de grupo): `addAgentDialog`, `agentConsole`, `agentStart`, `cliTour`,
`details`, `firstRunChecklist`, `firstTask`, `gettingStarted`, `navigation`, `projects`, `runtimes`, `sidebar`, `tour`.

## 4. Achados por área

### Agents
- **Onde:** barra lateral › Agents; `AgentGrid`/`AgentCard`; diálogos Add/Edit/Remove; menu de contexto; Console à direita.
- **Para que serve:** criar, iniciar e acompanhar agentes (cópia de um CLI numa pasta de projeto).
- **Consumidores:** `NewTaskDialog` (agentes do projeto), `Notices`, `Header`, orquestração.
- **[Confirmado]** Estado vazio com lista de 3 passos (instalar CLI, adicionar agente, iniciar e dar uma tarefa). Card `CREATED`
  mostra **Start** e **Stats** na frente; o verso tem Terminal, Pause, Start, Stop, Restart, Edit, Remove. Menu de contexto:
  Pause, Stop, Restart desabilitados e Start, Edit, Remove habilitados (passagem 2).
- **[Confirmado] Defeito:** a 1280×800 com o Console aberto, **New agent** aparece cortado ("New a…") porque o cabeçalho ganhou os
  indicadores de uso (`shots/flow-01-agents-with-agent.png`). Vale para o build com o WIP; no `HEAD` o cabeçalho é menor.
- **[Confirmado] Defeito de teste:** `agentCardResize.test.tsx` (3 casos) procura o botão "Resize alpha"; o canto de resize é um
  `div aria-hidden` com ponteiro (`AgentCard.tsx`, `ResizeCorner`) e o comentário manda quem usa teclado para Settings
  (existe a seção "Agent card size"). O teste ficou para trás do código.
- **[Desconhecido]** Iniciar, parar, reiniciar e pausar de verdade: exigem processo do CLI; cobertos só por `agentStart`/`restart`.
- **Impacto:** o botão principal da tela some em janela média; o resize por teclado depende de ir a Settings.
- **Recomendação:** **manter** em Workspace. Corrigir o cabeçalho antes de mover telas (D2 decide o layout) e alinhar os 3 testes.

### Tasks
- **Onde:** barra lateral › Tasks; `TaskTable`, `NewTaskDialog`, `TaskFollowUp`, `TaskEvidence`, `RoutingDecision`; `ConsoleTasks` no Console.
- **Para que serve:** criar trabalho (objetivo com uma tarefa), ver estado, cancelar, mover, repetir, aprovar verificação.
- **Consumidores:** `Notices`, `GettingStarted` (primeira tarefa), orquestração.
- **[Confirmado]** Diálogo com projeto, título, descrição, agente (**Automatic: Cortex picks a ready agent** ou um agente com seu
  estado) e modelo; avisa "No agent of this project is running: the task waits until one starts" com botão **Start <agente>**.
  Criada, a tarefa fica `READY`, 0 tentativas, com o motivo "Every suitable agent is busy or stopped…" e o detalhe
  "Router excluded 1 agent" (`shots/flow-03-task-created.png`).
- **[Confirmado] Lacuna:** a tabela (Objective, Task, Status, Attempts, Detail) não tem coluna de projeto nem de agente
  atribuído, nem busca, filtro ou ordenação. Com vários projetos não dá para separá-los.
- **[Confirmado] Ambiguidade:** o objetivo aparece **RUNNING** no Console (com Pause, Interrupt, Cancel) enquanto sua única
  tarefa está `READY` sem tentativa. O mesmo trabalho tem dois estados diferentes em dois lugares.
- **[Confirmado] Conceito sem saída:** `startConversation` e `createConversation` não têm chamador na UI; o Console só mostra
  os objetivos da conversa mais recente. Funciona porque há uma conversa só.
- **[Desconhecido]** Resultado, evidência de verificação, repositório e aprovação de tarefa de uma execução real (`TaskFollowUp`,
  `TaskEvidence`, `RepositoryPanel`): só por `firstTask`, `tasks`, `repositoryPanel`.
- **Impacto:** quem tem 2+ projetos ou 2+ tarefas perde o contexto; o "RUNNING" do Console induz a esperar algo que não roda.
- **Recomendação:** **manter** em Workspace e **corrigir** (colunas projeto/agente, filtro, e uma palavra de estado única para o objetivo).

### Approvals
- **Onde:** barra lateral › Approvals (badge); `ApprovalsView`; `Notices` (Review).
- **Para que serve:** responder a pedidos de permissão de ferramentas dos turnos em execução (Allow/Deny) e ver os decididos.
- **[Confirmado]** Duas listas, "Waiting for you" e "Decided"; vazias mostram "No agent is waiting for a permission." e "Nothing decided yet."
  Cada linha traz ferramenta, risco, resumo, agente e regra; quem decidiu (`automatic`, `user`, `timeout`, `turn_ended`,
  `withdrawn`, `role`, `yolo`). Pedido que espera demais ou cujo turno acaba é negado pelo Core.
- **[Confirmado] Dois "approve" diferentes:** a tela cobre só permissões de ferramenta. A aprovação de verificação de tarefa é o
  botão **Approve** na linha da tarefa (`isApprovable`: tarefa `BLOCKED` com causa `verification.*`). E "Automatic Decisions" e
  "YOLO mode" estão em Settings.
- **[Desconhecido]** Pedido real chegando: não gerado (exige agente rodando). Coberto por `approvals`, `policies`, `yolo`.
- **Impacto:** quem precisa agir tem de saber em qual dos dois lugares olhar; o badge só conta permissões.
- **Recomendação:** **simplificar** em Control: uma fila "Needs you" que junte permissões e verificação, as regras de decisão
  (Automatic Decisions, YOLO) ao lado, e o histórico "Decided" recolhido. Não mudar o comportamento das permissões.

### Context
- **Onde:** não há tela. Era o item desabilitado "Context", removido no WIT-25. O que existe é **Projects** (Configuration › Projects).
- **[Confirmado]** Projects mostra, para o projeto semeado, repositório (branch, head, árvore limpa, commits recentes), vínculo
  com GitHub, stack (JavaScript, TypeScript, React, Vitest, cada um com confiança e evidência) e arquivos de instrução com
  **Include / Exclude / Preview** (ADR 0039). Remover projeto exige remover antes seus agentes ("Remove its 1 agent first").
  O contexto entre tarefas é outra coisa: a capacidade `context_handoff` e o evento `handoff.published`.
- **[Confirmado] Divergência de documentação:** `docs/user-guide.md` ainda diz que Context, Resources, Events e Tools são "disabled"
  (linha 283) e que remover projeto "is absent" (linha 289); a tela tem **Remove project**.
- **[Decisão] Implementar ou retirar:** **retirar** o destino "Context" (já retirado) e tratar **Projects como o contexto real**,
  promovendo-o para Workspace. Implementar um gerenciador de contexto novo é módulo novo e está fora da sprint.

### Processes
- **Onde:** barra lateral › Processes; `ProcessTable`.
- **[Confirmado]** Tabela PID, PPID, Command, Owner, Kind, Started, Memory, com busca; vazia: "No processes running." e a nota de
  que o Codex só tem processo durante o turno. Relê ao abrir e por eventos `process.*`.
- **Lacunas:** só leitura (não encerra processo); não mostra o limite de processos ativos. **[Desconhecido]** com agente rodando.
- **Recomendação:** **manter** em Activity.

### Runtimes
- **Onde:** barra lateral › Runtimes; `RuntimesView`; é o destino de `open-runtimes`.
- **[Confirmado]** Na máquina de teste: Claude Code **Ready** (2.1.327, `~\.local\bin\claude.exe`), Codex **Ready** (0.166.0);
  OpenCode ficou em "Checking…" durante a passagem. `first_run: true` abre o guia e a configuração inicial. Instalação por
  winget/npm/instalador oficial, sem administrador.
- **[Confirmado] Ambiguidade:** no cabeçalho, "Claude Code **Unavailable**" (limite de plano indisponível, WIP) convive com
  Runtimes mostrando Claude Code **Ready**.
- **[Desconhecido]** Instalação real e o estado final do OpenCode.
- **Recomendação:** **integrar** em Settings, mantendo `open-runtimes` e o redirecionamento da primeira execução. É o item com mais
  chamadores (seção 3.2) e 13 testes que o citam.

### Resources
- **Onde:** não há tela (item desabilitado removido no WIT-25).
- **[Confirmado]** Só existe o limite `resources.max_active_processes` (padrão 6, só no `config.json`), aplicado por `ResourceLimit`
  ("There is no queue: a request over the limit is refused"). A UI só mostra o erro `resource.limit_reached` (`plainError.ts`).
- **[Decisão] Implementar ou retirar:** **retirar** como tela. Mostrar "N de 6" exigiria um DTO novo no Core; adiar.

### Events
- **Onde:** não há tela. Eventos são um barramento em memória que a UI usa só para reler listas (seção 3.4).
- **[Confirmado]** Não há histórico no app; o que existe é o log em disco (Settings › Diagnostics › Open logs folder) e as
  "Recent runs" dos Hooks.
- **Recomendação:** **não** criar tela. Em Activity fica só Processes até existir um registro persistente (módulo novo, fora da sprint).

### MCP
- **Onde:** Configuration › MCP (badge de pedidos pendentes também na engrenagem); `McpView`.
- **[Confirmado]** Servidor "Running", endpoint `http://127.0.0.1:<porta>/mcp`, "Public URL: Local only"; token de usuário
  **off** com Turn on / Copy token / Regenerate; pedidos de autorização; clientes conectados com Revoke.
- **[Confirmado] Defeito a avaliar:** com o token **desligado**, **Copy token** e **Regenerate** continuam habilitados e
  `reveal_local_token` **devolveu um token** (`local_token_status` = `enabled: false`). **[Desconhecido]** se o servidor aceita esse
  token enquanto está desligado. Não foi alterado: é comportamento de permissões.
- **[Confirmado] Lacunas de gerência:** não há interruptor do servidor nem da porta (só `config.json` e reinício); a tela gerencia
  **clientes que entram no Cortex**, não servidores MCP que um agente usaria; não há trecho pronto para configurar um cliente.
- **Recomendação:** **manter** em Extensions e **corrigir**: desabilitar Copy/Regenerate com o token off (se o Core confirmar) e
  decidir se o interruptor e o trecho de conexão entram (exigem comando novo no Core: D4, não D3).

### Tools
- **Onde:** não há tela. "Tools" aparece em três lugares sem relação entre si: a ferramenta de cada pedido em Approvals, as
  chamadas de ferramenta no feed do Console, e o grupo "Tools" de Projects (Vitest, ferramentas detectadas no repositório).
  O catálogo de ferramentas que o servidor MCP oferece (`crates/cortex-mcp/src/tools.rs`) não tem tela.
- **Recomendação:** **retirar** do agrupamento. Se um dia houver catálogo, é uma seção de MCP, não uma página.

### Skills
- **Onde:** Configuration › Skills; `SkillsView`.
- **[Confirmado]** Varre as pastas de skills (a da casa do usuário entrou: 20 skills, todas `disabled`, cada uma com **Enable**);
  tabelas "Skills found", "Not valid", "Conflicts" e "Effective set" por agente. Enable/Disable por skill (`set_skill_enabled`).
- **[Desconhecido]** O efeito de habilitar numa execução real.
- **Recomendação:** **manter** em Extensions.

### Behaviours
- **Onde:** Configuration › Behaviours; `BehavioursView`.
- **[Confirmado]** Só leitura: "Add them to the file behaviors.json (…); Cortex reads it when it starts." Valores efetivos por agente
  (default, global, projeto, agente). Vazio nesta máquina.
- **Lacunas:** não há criar nem editar; "Refresh" não relê o arquivo (diz que ele é lido ao iniciar). Sem teste de tela.
- **Recomendação:** **simplificar**: manter como leitura e tirar o "Refresh" se ele não relê, ou avisar "reinicie". Candidata a ser
  uma seção de Extensions com Hooks.

### Hooks
- **Onde:** Configuration › Hooks; `HooksView`.
- **[Confirmado]** Só leitura: lista de `hooks.json` e "Recent runs"; vazio: "No hook has run since Cortex started." Mesma ressalva de
  reinício. Sem teste de tela; o Rust tem `crates/cortex-bootstrap/tests/hooks.rs`.
- **Recomendação:** **manter** em Extensions, com o mesmo tratamento de Behaviours.

### Fora da lista, mas na navegação
- **Apps:** instaladores de MyCortex e Cortex-Edit ("Ready", Install). **[Desconhecido]** instalação (rede). Não tem lugar no
  agrupamento proposto. **[Decisão]**.
- **Settings (General):** My Account, Getting started, Automatic Decisions, YOLO mode, Default Model, Appearance, Agent card size,
  Notifications, Startup, Default workspace folder, Diagnostics. "Models" e "Account" do agrupamento são seções daqui.
- **Console / Composer:** há um segundo **New task** dentro do Console ("context: workspace"), além do botão do cabeçalho.

## 5. Fluxo completo

| Etapa | O que existe | O que falta (estado/ação) |
| --- | --- | --- |
| Selecionar projeto | `Connect folder…` em Configuration › Projects (3 cliques: engrenagem › Projects › botão); select de projeto dentro do `NewTaskDialog` e do `AddAgentDialog` | Não há "projeto atual": cada diálogo repete a escolha e a tabela de tarefas não filtra. O aviso "No project yet. Add an agent first" não cita Projects |
| Criar tarefa | `NewTaskDialog` (título, descrição, agente, modelo); Ctrl+Enter | Sem prioridade, dependências ou critério de aceite na UI (o Core tem); sem modelos de tarefa |
| Agente ou automático | "Automatic: Cortex picks a ready agent"; notas de prontidão com **Start <agente>** | Não inicia o agente e dá a tarefa de uma vez; o motivo da espera só aparece depois, em "Show details" |
| Acompanhar execução | Tabela com status e tentativas; Console com feed; Processes | Sem projeto/agente na linha, sem progresso por tarefa na tabela, objetivo RUNNING com tarefa READY |
| Revisar resultado | `TaskFollowUp`, `TaskEvidence`, `RepositoryPanel` | **[Desconhecido]** ao vivo; não há um lugar único "o que mudou e o que decidir" a partir da linha da tarefa |
| Aprovações | Approvals (permissões) e **Approve** na linha (verificação); Notices com Review | Duas filas, um badge só; sem ligação da permissão à tarefa que a pediu além do nome do agente |

## 6. Agrupamento-alvo (hipótese contra evidência)

| Grupo proposto | Hoje | Veredito |
| --- | --- | --- |
| Workspace (Agents, Tasks) | Agents e Tasks na barra lateral | **Confirmado**, com **Projects** incluído: é o passo 1 do fluxo e hoje está escondido na Configuration |
| Activity (Processes, Events) | Só Processes | **Ajuste:** Events não tem tela nem dados persistidos; Activity = Processes |
| Control (Approvals, Permissions) | Approvals na barra; Automatic Decisions e YOLO em Settings | **Confirmado:** Permissions já é conteúdo existente, só mudaria de lugar |
| Extensions (MCP, Tools, Skills, Behaviors, Hooks) | MCP, Skills, Hooks, Behaviours na Configuration | **Ajuste:** Tools não existe; os 4 existentes já formam o grupo |
| Settings (Runtimes, Resources, Models, Account) | General (Models, Account, Appearance…) e Runtimes na barra | **Ajuste:** Resources não existe; mover Runtimes é o de maior risco |
| (fora da hipótese) | Apps | **[Decisão]** precisa de lugar ou saída |

Critérios para mover uma tela: (1) quantos chamadores internos ela tem (seção 3.2); (2) se está no caminho da primeira
execução; (3) se há teste que cita o rótulo; (4) se a ação é frequente. Runtimes falha em (1)–(3); Projects ganha em (2).

## 7. Riscos e bloqueios

- **Árvore não commitada.** O D2 e o D3 precisam partir de um estado commitado ou, no mínimo, não podem assumir que o cabeçalho
  com indicadores de uso e a fiação de YOLO/snapshots (WIP) ficam como estão.
- **Teste de arquitetura.** A sessão do WIT-36 relatou um teste de arquitetura falhando em `usage/opencode.rs`; não reproduzi.
- **Rust na árvore real não foi rodado** por esta sessão: dois agentes de IA compilando no mesmo `target/` brigam por trava, e o
  antivírus já apagou executáveis de build hoje (nota da outra sessão). Os resultados Rust da seção 2 são de uma cópia.
- **O `.exe` usado é de 13:25.** Comportamento descrito é o dele; o código atual tem mais comandos.
- **Eu não vi** uma execução de agente, uma aprovação de permissão nem um resultado de tarefa. Qualquer decisão do D5 sobre
  "revisar resultado" precisa de uma rodada real com modelo barato, com autorização de custo.

## 8. Recomendações priorizadas para o Dia 2

1. **Decidir os 4 ajustes de agrupamento** (seção 6) e registrar como ADR curto: Projects em Workspace; Activity = Processes;
   Permissions movido para Control; Tools, Resources, Events fora; destino de Apps.
2. **Decidir o layout do cabeçalho** (indicadores de uso × botões primários × Console) antes de mexer na navegação: hoje o botão
   principal é cortado a 1280×800.
3. **Desenhar a fila única de Approvals** (permissões + verificação de tarefa), sem alterar o comportamento das permissões.
4. **Congelar os chamadores de navegação** (seção 3.2) como contrato do D3: `runFix`, `guideAction`, `Tour`, `Notices`,
   `FirstRunChecklist`, `NewTaskDialog`. E listar os 13 testes que citam "Runtimes".
5. **Perguntar ao Core** (sem mudar permissões): `reveal_local_token` deve responder com o token desligado? Se não, é correção
   pequena de UI + Core no D4.
6. **Itens para o D4:** colunas projeto/agente e filtro na tabela de Tasks; palavra única de estado do objetivo;
   Behaviours/Hooks "Refresh" que não relê; 3 testes de `agentCardResize`; atualizar `docs/user-guide.md` (linhas 283 e 289);
   decidir o destino dos 5 comandos de proposta e do conceito de conversa (código sem entrada na UI).
7. **Para o D5:** passo "selecionar projeto" fora da Configuration; atalho "iniciar o agente e criar a tarefa".

Decisões que dependem do usuário: onde fica **Apps**; se **Projects** sobe para Workspace; se o interruptor do servidor MCP e o
trecho de conexão entram (comando novo no Core); se uma rodada real com modelo entra no D5 (custo).

## 9. Arquivos criados ou alterados por esta sessão

Nenhum arquivo de código do produto foi alterado pela auditoria.

- `Planning/sprint-simplificação/S14-D1-relatorio.md` (este relatório).
- `Planning/sprint-simplificação/evidence-d1/` (logs, 19 capturas de tela, scripts de CDP, baseline de testes).
- `Planning/sprint-simplificação/recovery-wip-2026-11-18/` e os arquivos restaurados por ele (seção 10).

## 10. Incidente: restauração do WIP

**O que aconteceu.** Ao montar o script que abre uma segunda passada da janela, esta sessão incluiu por engano, num mesmo
comando, `git checkout HEAD -- .` na raiz do Cortex-Core, às 13:47:26. Isso descartou as modificações não commitadas de todos os
arquivos rastreados (cerca de 100, de várias sessões, na branch `feat/skills-yolo-snapshots-colab`). Arquivos novos (não
rastreados) ficaram. Nada disso foi pedido. A outra sessão (WIT-36) tinha anotado a causa como "desconhecida"; era esta.

**O que foi feito.**

1. Avisei a sessão do WIT-36 por mensagem; ela já reaplicava o próprio trabalho a partir do `file-history` e criou
   `refs/backup/skills-yolo-snapshots-colab`.
2. O WIP das sessões anteriores (monitor de uso, pasta `.cortex` do workspace, `stdin` do `CommandSpec`, pin de
   `@tauri-apps/plugin-dialog`) só existia nos transcripts. Reexecutei os `Edit`/`Write` e os scripts Python deles sobre uma cópia
   do `HEAD`, mesclei em 3 vias com a árvore atual e validei numa cópia fora do repositório: `tsc` limpo; Vitest 1125 passam e
   os mesmos 3 do baseline falham; testes lib Rust 520/544/398; `cargo check --tests` limpo; 78 testes do desktop (inclui o do
   monitor de uso) e 4 de workspaces.
3. Com a sessão do WIT-36 parada e a árvore igual à da mescla, apliquei 25 arquivos (tudo ou nada, com cópia do que foi
   substituído) e criei `refs/backup/restored-wip-2026-11-18`. `tsc` na árvore real: sem erros.

**O que fica em aberto.** Não é exato: `dto.rs` precisou renomear um `mod tests` duplicado para `usage_tests`; passos de
`rustfmt`/PowerShell não foram reexecutados; qualquer edição fora dos transcripts não tem como voltar; as suítes Rust completas não
rodaram na árvore real. Detalhes e como desfazer: `recovery-wip-2026-11-18/README.md` e o zip ao lado.

**Para o usuário conferir:** `git diff --stat` (cerca de 60 arquivos de código modificados), abrir o app e ver o cabeçalho com
os indicadores de uso, e rodar a suíte completa antes de commitar. Recomendo commitar logo, em commits por tema, para que isso
não se repita.

# ADR 0044 — Arquitetura de navegação em cinco áreas

- **Status:** aceito (S14, Dia 3, 2026-11-19: implementado; desvios na seção "Implementação"). Em 2026-11-18 o usuário **aprovou
  A1 (Projects em Workspace) e A5 (Apps em Settings)**. Os demais ajustes da seção 3 seguem pela evidência citada.
- **Data:** 2026-11-18 (revisado em 2026-11-19: limite de largura do Console, de 1100 para 1160; risco de árvore suja encerrado)
- **Contexto:** a auditoria do Dia 1 (`Planning/sprint-simplificação/S14-D1-relatorio.md`) mostrou uma navegação em dois níveis
  improvisados (barra principal com 6 itens, engrenagem com uma segunda barra de 6), itens que já não existem citados em prompts e
  documentação, e telas fora do lugar (Runtimes no caminho principal, Projects escondido na Configuration, permissões
  misturadas com preferências). A sprint pede cinco áreas: Workspace, Activity, Control, Extensions e Settings.
- **Substitui em parte:** a decisão de navegação do `docs/ux-audit.md` (WIT-25, seção 4: "cinco itens + Configuration, no máximo dez
  seções"), que foi superada pelo ADR 0039 (Projects) e pelo item Apps.

## Diagnóstico (o que já existe, confirmado no código de 2026-11-18)

- **Não há roteador, URL nem persistência de navegação.** A tela atual é `useState<Screen>("agents")` no `Shell`; `Screen` tem 12
  valores (`Sidebar.tsx`). O que a janela guarda ao recarregar a página é só o agente selecionado (`windowMemory.ts`,
  `sessionStorage`, chave `cortex.selectedAgent`) e o tema (`localStorage`, `theme.ts`). Preferências (tamanho do card, notificações,
  pasta padrão, início com o Windows) vivem no Core (`get_preferences`). Nada disso guarda "a última tela".
- **Não há pontos de entrada externos.** Sem plugin de deep link, bandeja, menu nativo, atalho global ou argumento de linha de comando
  no desktop: o `tauri.conf.json` tem uma janela (`minWidth` 760, `minHeight` 520), o `capabilities/default.json` só libera eventos,
  janela e `dialog:allow-open`, e o `Cargo.toml` do host só traz `tauri-plugin-dialog`. Não há atalho de teclado de navegação: os
  `keydown` são locais (Esc em diálogos e menus, setas em menus). O CLI `cortex` e o servidor MCP não abrem telas.
- **"Deep links" são chamadas internas a `navigate`** (lista na seção 11). Um nome de tela também aparece em texto do Core:
  `setup.rs:1208` ("Choose one of the runtimes the Runtimes screen lists.") e o adaptador do Claude Code (`lib.rs:228`, "Install Claude
  Code from Cortex's Runtimes screen").
- **A tela não se adapta à largura.** `.shell` é um `flex` de largura fixa: sidebar 200 px, `SettingsNav` 176 px, painel Console
  `clamp(280px, 26vw, 360px)`; a janela pode ter 760 px. Com a Configuration e o Console abertos a 760 px sobram 104 px para a tela.
  Não há `@media` na estrutura (só em `AppsView` e `CliTour`). A 1280×800, com o Console aberto, o botão principal do cabeçalho é
  cortado (capturas do Dia 1).
- **"Automatic Decisions" é um interruptor só (`automatic_decisions`) com dois efeitos:** `approvals.rs:204` (permissões de baixo risco
  passam sem perguntar) e `model_routing.rs:76` (o roteador local escolhe o modelo da tarefa). `update_settings` grava esse valor
  junto com `default_model`. Hoje a seção está em Settings.
- **"Collaboration" não é uma tela:** é uma seção no topo de Skills (`SkillsView.tsx`) e uma nota no primeiro uso de Runtimes.
  O guia manda o usuário dela para a página MCP quando o servidor está desligado (`collaboration.mcp_off`).
- **Os testes de navegação protegem a decisão antiga.** `navigation.test.tsx` e `sidebar.test.tsx` exigem "exatamente cinco" itens
  principais, no máximo onze destinos nas duas barras e a **ausência** de "EXTENSIONS", "MCP", "Skills", "Hooks", "Behaviours",
  "Projects" na barra principal. A constante `MAIN` não inclui Apps, então o sexto item nunca foi verificado.

## Decisões

### 1. Modelo

Duas camadas: **área** (5, na barra principal) e **página** (15, dentro da área). Uma **rota** é uma página mais, opcionalmente,
uma âncora; ela **não carrega ação nem decisão**. Não se introduz roteador de URL: o `Shell` continua guardando o estado, agora
como `PageId` (`"workspace/agents"`). O contrato está no apêndice.

### 2. Áreas, páginas e responsabilidades

| Área | Responsabilidade | Páginas (ordem na barra) | Origem hoje |
| --- | --- | --- | --- |
| **Workspace** | O que há no workspace atual (a pasta de dados em uso) e o que se faz com isso: conectar projetos, rodar agentes, dar tarefas | **Agents**, **Tasks**, **Projects** | Agents, Tasks (barra principal); Projects (Configuration) |
| **Activity** | O que está rodando agora | **Processes** | Processes |
| **Control** | Quem decide o quê: o que espera pelo usuário e as regras de decisão automática | **Approvals**, **Permissions** | Approvals; seções "Automatic Decisions" e "YOLO mode" de Settings |
| **Extensions** | O que amplia ou liga o Cortex a outras ferramentas | **MCP**, **Skills**, **Hooks**, **Behaviours** | MCP, Skills, Hooks, Behaviours (Configuration) |
| **Settings** | Como o Cortex é configurado nesta máquina | **General**, **Runtimes**, **Models**, **Account**, **Apps** | Settings (dividido), Runtimes, Apps |

Conteúdo das páginas novas, só com o que já existe:

- **Permissions:** as seções "Automatic Decisions" e "YOLO mode" inteiras, com o mesmo diálogo de confirmação do YOLO.
- **Models:** "Default Model" e o estado do roteador (`router.state`, `name`, `detail`, só leitura). O interruptor continua em Permissions.
- **Account:** "My Account" (entrar, GitHub) hoje no topo de Settings; a âncora `settings-my-account` passa a ser a própria página.
- **General:** Getting started, Appearance, Agent card size, Notifications, Startup, Default workspace folder, Diagnostics.
- **Approvals:** a lista atual ("Waiting for you", "Decided") e um segundo grupo, "Task verification", com as tarefas que
  `isApprovable` aceita (`BLOCKED` com causa `verification.*`), usando o mesmo `approve_task`. O botão **Approve** continua também na
  linha da tarefa. Nenhum comportamento de permissão muda.

### 3. Ajustes ao mapeamento do prompt, com justificativa

| # | Ajuste | Evidência | Efeito |
| --- | --- | --- | --- |
| A1 | **Projects entra em Workspace** (aprovado pelo usuário, 2026-11-18) | Conectar uma pasta é o primeiro passo do fluxo e hoje exige engrenagem › Projects › botão (D1, seção 5); `ProjectsView` é o único lugar de "contexto" real (ADR 0039) | Workspace = Agents, Tasks, **Projects** |
| A2 | **Events não vira página** (revisto no Dia 4, ADR 0045: virou Activity › Events, só com o que chegou à janela) | O barramento é em memória; a UI só o usa para reler listas; não há histórico (D1, 3.4) | Activity = Processes. Retirada segura (seção 10) |
| A3 | **Tools e Resources não viram página** | Tools: o servidor MCP expõe 35 tools que a janela não lista (`docs/user-guide.md:201`), sem API de listagem para a UI. Resources: só `resources.max_active_processes` no `config.json` | Retiradas; reentram como seção de MCP / contador de Processes quando o Core expuser dados |
| A4 | **"Automatic Decisions" fica inteira em Permissions** | Um interruptor controla permissão e roteamento (`approvals.rs:204`, `model_routing.rs:76`); separar mudaria a semântica. O usuário precisa ver que ele afeta permissões | Models só lê o roteador e diz onde está o interruptor |
| A5 | **Apps vai para Settings** (aprovado pelo usuário, 2026-11-18) | Instala outros produtos (MyCortex, Cortex-Edit); não amplia agentes nem entra no fluxo principal; fora da hipótese do Dia 1 | Settings › Apps. Reversível: é uma linha na tabela |
| A6 | **Runtimes mantém o nome** | Mensagens do Core o citam (`setup.rs:1208`, `claude-code/lib.rs:228`) e 13 arquivos de teste o citam | "Settings › Runtimes" continua verdadeiro nas mensagens |

Sem ajuste (e por quê): o nome **Workspace** não colide com o seletor do rodapé ("WORKSPACE" + caminho, ADR 0017). O seletor troca
*qual* workspace está em uso; a área mostra *o conteúdo* dele. O rodapé mantém o rótulo. A grafia **Behaviours** da interface
fica (o Core usa `behaviors`; o brief usa "Behaviors").

### 4. Tabela de migração atual → alvo

| Hoje | Id atual | Alvo | Observação |
| --- | --- | --- | --- |
| Sidebar › Agents | `agents` | Workspace › Agents | Página inicial da área |
| Sidebar › Tasks | `tasks` | Workspace › Tasks | |
| Configuration › Projects | `projects` | Workspace › Projects | Sobe um nível |
| Sidebar › Processes | `processes` | Activity › Processes | |
| Sidebar › Approvals (badge) | `approvals` | Control › Approvals | Badge passa à área e à página |
| Settings › Automatic Decisions, YOLO | `settings` | Control › Permissions | Seções movidas inteiras |
| Configuration › MCP (badge) | `mcp` | Extensions › MCP | Badge de autorizações passa à área |
| Configuration › Skills | `skills` | Extensions › Skills | A seção Collaboration continua no topo |
| Configuration › Hooks | `hooks` | Extensions › Hooks | |
| Configuration › Behaviours | `behaviours` | Extensions › Behaviours | |
| Settings › General (restante) | `settings` | Settings › General | Id antigo `settings` aponta aqui |
| Sidebar › Runtimes | `runtimes` | Settings › Runtimes | Redirecionamento da primeira execução mantido |
| Settings › Default Model | `settings` | Settings › Models | |
| Settings › My Account | `settings` | Settings › Account | Substitui a âncora e o `setTimeout` do `AccountMenu` |
| Sidebar › Apps | `apps` | Settings › Apps | A5, aprovado |
| Gear do rodapé | — | Área Settings (último item da barra) | O badge de MCP sai da engrenagem |
| Console (painel direito) | — | Fica como está, em todas as áreas | Ver seção 7 |
| Rodapé: Feedback, WORKSPACE, conta | — | Fica como está | `onSwitchWorkspace`, `AccountMenu` |
| Getting started, CliTour, Tour | sobreposições | Fica como está | Rotas de entrada mudam (seção 11) |
| Context, Resources, Events, Tools | (removidos no WIT-25) | Sem página | Nomes retirados mapeiam para a página que tem o conteúdo real (apêndice, `RETIRED_NAMES`) |

Todo valor de `Screen` aparece na tabela; o apêndice traz o mapa tipado e a verificação.

### 5. Estado de navegação

- **Área ativa:** a da página atual. Item da área e item da página com `aria-current="page"`; o `h1` do cabeçalho é o nome da página.
- **Ao escolher uma área,** abre a **última página visitada nela** nesta janela; na primeira vez, a primeira da lista. A lista tem uma
  página inicial por área: Workspace › Agents, Activity › Processes, Control › Approvals, Extensions › MCP, Settings › General.
- **Persistência:** só na janela (`sessionStorage`, chave `cortex.route`, valor `v1:<PageId>`), como o agente selecionado. Nada vai para o Core:
  as preferências não mudam e não há migração. Valor ausente, de outra versão ou desconhecido é ignorado e abre Workspace › Agents.
- **Primeira execução:** o que `Shell` faz hoje (guia, CliTour, ou Runtimes se os CLIs nunca foram configurados) vence a memória.
- **Troca de workspace:** a memória de rota é descartada (a janela recarrega o Core).
- **Foco:** ao trocar de página o foco vai para o `h1` da página (`tabIndex={-1}`), não para o primeiro botão.
- **Badges:** Control = permissões esperando + tarefas aprováveis; Extensions = autorizações MCP pendentes (também no item MCP). O nome
  acessível diz o que conta ("Control, 3 waiting"). O número só informa; abrir uma página nunca decide nada.

### 6. Hierarquia e nomes

Barra principal (de cima para baixo): marca, **Workspace, Activity, Control, Extensions**, e no rodapé **Settings**, Feedback, o
bloco do workspace (com o indicador de uso, ver seção 7) e a conta. Dentro da área, a navegação de páginas é a segunda coluna
(176 px) que hoje serve a Configuration, e só aparece quando a área tem mais de uma página (Activity não tem). Nomes em inglês, como
na interface. Rótulos de página iguais aos de hoje, para que mensagens, guia e documentação continuem verdadeiras.

### 7. Telas estreitas

A janela tem `minWidth` 760. Quatro faixas, por largura da janela:

| Largura | Barra principal | Páginas da área | Console |
| --- | --- | --- | --- |
| ≥ 1280 | 200 px | coluna de 176 px | aberto por padrão |
| 1160–1279 | 200 px | coluna de 176 px | fechado por padrão; ao abrir, fica ao lado da tela |
| 900–1159 | 200 px | faixa de abas sob o cabeçalho (36 px) | fechado; ao abrir, sobrepõe a tela pela direita (`min(360px, 100%)`) |
| 760–899 | trilho de 56 px (só ícones; nome em `aria-label` e dica) | faixa de abas com rolagem horizontal | sobreposição, como acima |

Garantia: a tela principal nunca fica abaixo de 480 px. Conta (Console ao lado = `clamp(280px, 26vw, 360px)`): 1280 → 1280 − 200 − 176 − 333 = 571;
1160 → 1160 − 200 − 176 − 302 = 482 (por isso o limite é 1160: a 1100 daria 438); com o Console fechado ou sobreposto o menor valor
é 760 − 56 = 704. O padrão do Console é decidido ao montar (`window.innerWidth ≥ 1280`); o botão do usuário vale depois e não é
persistido. As faixas usam `@media (max-width)`; nada mede a janela por JavaScript além desse padrão.

**Cabeçalho (40 px, também barra de título):** título e contagem à esquerda (truncam com reticências, `min-width: 0`); à direita, as
ações da página e, por último, o botão do Console, todos com `flex-shrink: 0`. A ação principal fica imediatamente à esquerda do
botão do Console, e nunca à direita dele. O indicador de uso (`UsageMonitor`) sai do cabeçalho: é global, não da página; vai para o
bloco do workspace no rodapé da barra principal (revisão 2026-11-21, ADR 0051: o indicador saiu; o uso fica na página Workspace > CLI usage). O botão principal deixa de ser cortado em qualquer largura ≥ 760.

### 8. Páginas sem acesso, sem dados e com erro

Uma página **nunca desaparece** por falta de acesso: mostra por que está bloqueada e a única ação que resolve, que é uma rota (link)
ou uma correção que já existe (`FixId`). Estados (`PageState` no apêndice): `loading`, `empty`, `blocked`, `error`, `ready`.

| Página | `empty` / `blocked` (texto de hoje, salvo indicação) | Ação |
| --- | --- | --- |
| Workspace › Agents | "No agents yet." + lista de 3 passos (`FirstRunChecklist`) | New agent; Runtimes se não há CLI |
| Workspace › Tasks | "No tasks yet. Create one with New task." Sem projeto: **novo texto** "Connect a project first" | rota para Workspace › Projects (hoje o texto diz "Add an agent first") |
| Workspace › Projects | "No projects yet. Connect a folder…" | Connect folder… |
| Activity › Processes | "No processes running." | — |
| Control › Approvals | "No agent is waiting for a permission." / "Nothing decided yet." | — |
| Control › Permissions | `settings` nulo: carregando; erro do Core: `ErrorNotice` | — |
| Extensions › MCP | servidor desligado: "The MCP server is off…" (bloqueada, sem token nem pedidos) | editar `config.json` (texto de hoje) |
| Extensions › Skills, Hooks, Behaviours | vazios: "Add … to <caminho>" | — |
| Settings › Runtimes | verificando / ausente / instalando (estados de hoje) | Check again; Install selected |
| Settings › Models | roteador `not_configured`: "none · not configured" | — |
| Settings › Account | "Not signed in." (opcional) | Sign in |
| Todas | Core fora do ar ou falho: o `Loader` cobre a janela inteira (inalterado) | Reset |

Erros de leitura usam o `ErrorNotice` de hoje, com os "Show details" já existentes. Nenhum texto técnico novo aparece por padrão.

### 9. O usuário no controle das permissões

1. Rotas não carregam ação nem parâmetro de decisão. Não existe rota "aprovar".
2. `Notices` › **Review** só navega para Control › Approvals; o aviso é dispensado, o pedido não.
3. O contador de Control só conta. Abrir, fechar ou trocar de página não responde, adia nem cancela pedido algum.
4. "Automatic Decisions" e "YOLO mode" ficam juntas em Control › Permissions, com os mesmos textos de risco e o mesmo diálogo de
   confirmação do YOLO. O `YoloBanner` continua global e visível em toda página.
5. Models mostra o estado do roteador e aponta para Permissions; não grava `automatic_decisions`. As duas páginas chamam o mesmo
   `saveSettings(automatic, model)` passando o valor atual da outra metade (mesma regra de hoje).

### 10. Áreas sem função comprovada: retirada segura

Nenhuma é "apresentada como pronta". Nenhuma tem código para remover: já saíram da barra (WIT-25). O que resta é texto.

| Nome | Consumidores hoje | Compatibilidade | Dados | Plano reversível |
| --- | --- | --- | --- | --- |
| **Context** | `docs/user-guide.md:283` ("disabled"); `README.md:36`; testes que afirmam a ausência (`sidebar.test`, `navigation.test`) | Nada no Core ou no IPC | Nenhum. O contexto real (instruções, stack) fica em Projects | Corrigir a documentação. Voltar = nova entrada em `AREAS` com `status: "live"` quando houver gerenciador de contexto (fora desta sprint) |
| **Resources** | mesmos textos; `resources.max_active_processes` só no `config.json`; erro `resource.limit_reached` (`plainError.ts`) | Config e erro seguem como estão | Nenhum | Futuro: "N de limite" no cabeçalho de Processes, exige DTO novo (D4) |
| **Events** | mesmos textos; `events.rs` encaminha ~40 tipos só para reler listas | Barramento inalterado | Nenhum persistido; log em disco (Diagnostics) | Entra quando existir registro persistente (módulo novo) |
| **Tools** | mesmos textos; catálogo de 35 tools no servidor MCP, sem listagem para a UI | MCP inalterado | Nenhum | Seção "Tools" em MCP quando houver IPC de listagem |

Os testes que afirmam a ausência continuam e passam a cobrir o novo modelo.

### 11. Pontos de entrada

Externos: **nenhum** (seção Diagnóstico). Internos, que o Dia 3 precisa preservar com o destino novo:

| De | Hoje | Destino |
| --- | --- | --- |
| `runFix("open-runtimes")` (`FirstRunChecklist`, `NewTaskDialog`, erros de `plainError.ts`) | `runtimes` | Settings › Runtimes |
| `runFix("open-mcp")` | `mcp` | Extensions › MCP |
| `runFix("open-processes")` e padrão | `processes` | Activity › Processes |
| `Notices` › Review | `approvals` | Control › Approvals |
| `guideAction("open-runtimes")` e `startup` (CLIs nunca configurados) | `runtimes` | Settings › Runtimes |
| `guideAction("new-agent" \| "open-console")` | `agents` (+ diálogo / painel) | Workspace › Agents |
| `GettingStarted.onTaskAction` | `tasks` (+ diálogo) | Workspace › Tasks |
| `GettingStarted.onOpenSettings`, `AccountMenu` › Manage account | `settings` + âncora | Settings › Account |
| `SidePanel.onOpenTasks` ("View all tasks") | `tasks` | Workspace › Tasks |
| `Tour` (7 passos: agents, tasks, approvals, processes, runtimes, config, agent) | `data-tour` na barra | Passos apontam para as áreas: `area-workspace`, `area-control`, `area-activity`, `settings/runtimes`, `area-extensions`; texto dos passos atualizado |
| Guia/Tour (texto) "the Tasks screen", "Settings › Skills" | — | Continuam verdadeiros: os nomes de página não mudam |
| Mensagens do Core "Runtimes screen" | — | Continuam verdadeiras (A6); passar a "Settings › Runtimes" é opcional e fora do D3 |

### 12. Compatibilidade

- **Core, CLI e MCP:** sem mudança. Nenhum contrato IPC novo; nenhuma ação nova; permissões intactas. `cortex` (CLI) e o servidor MCP
  não dependem de telas.
- **IDs antigos:** `navigate(screen)` continua aceitando os 12 valores de `Screen` via `LEGACY_SCREEN` até o passo 6.
- **Testes** (rodada do Dia 1): `name: "Agents"` 16 arquivos/44 usos, `name: "Tasks"` 6/32, `name: "Settings…"` 7/29, `"Configuration"`
  7/16, `name: "Processes"` 5/15, `name: "Runtimes"` 6/11, `name: "Skills"` 4/13. Os que **definem** a decisão antiga e têm de ser
  reescritos: `navigation.test.tsx`, `sidebar.test.tsx`, `settingsNav.test.tsx`; os que **citam** rótulos e precisam de ajuste de
  consulta: `headerActions`, `tour`, `cliTour`, `gettingStarted`, `firstRunChecklist`, `firstTask`, `runtimes`, `projects`,
  `mcp`, `approvals`, `policies`, `settings`, `appsView`.
- **Documentação a atualizar no Dia 3:** `docs/user-guide.md` (linhas 21, 29, 33, 166, 204, 239, 283–284; a 33 ainda fala em
  duas abas Orchestrator/Console), `README.md:36`, `docs/installation.md:74`, `docs/reference.md` (seções "Sidebar" e "Header (every screen)", linhas 843–862).
  `apps/docs/generated/*` é gerado: rodar o gerador depois.

### 13. Implementação incremental e caminho de retorno

Cada passo é um commit que compila e passa nos testes; reverter o commit volta ao estado anterior.

1. **Contrato sem efeito visível:** `src/navigation.ts` (apêndice) + testes de unidade (cobertura de `Screen`, `parseRoute`). O
   `Shell` passa a guardar `PageId` e a renderizar as mesmas 12 telas via `LEGACY_SCREEN`; `navigate` aceita os dois formatos.
2. **Dividir `SettingsView`** em componentes de seção (`AutomaticDecisionsSection`, `YoloSection`, `DefaultModelSection`,
   `AccountSection`, `GeneralSections`) sem mudar o que a página mostra.
3. **Nova barra:** `AreaNav` (5 áreas) e `PageNav` (generaliza `SettingsNav`), atrás de `const NAVIGATION = "areas" | "legacy"`;
   `legacy` mantém `Sidebar` e `SettingsNav` atuais. **É o caminho de retorno:** trocar a constante devolve a barra antiga, e a
   memória de rota (`sessionStorage`, versionada e só da janela) não precisa de migração em nenhum dos sentidos.
4. **Mover páginas e rotas internas:** Projects, Runtimes e Apps; Permissions e Models; grupo "Task verification" em Approvals;
   atualizar os pontos de entrada da seção 11 e os `data-tour`.
5. **Cabeçalho e largura:** ordem das ações, truncamento, faixas da seção 7, indicador de uso no rodapé. O `UsageMonitor` e o
   `YoloBanner` já estão commitados (`dc7b8ea`); mover o monitor é mudança nossa, sem conflito com trabalho aberto.
6. **Testes e documentação** reescritos; remover `Sidebar`/`SettingsNav` antigos e a constante depois de uma versão.

### 14. Consequências e riscos

- **Mais páginas (15) do que o limite antigo (11).** Cada área mostra no máximo 5 e a barra principal mostra 5; o limite antigo era
  sobre destinos visíveis ao mesmo tempo, e esse número cai (5 áreas + até 5 páginas).
- **Dois cliques para Agents e Tasks a partir de outra área.** Mitigado pela memória da última página e pela página inicial.
- **Trabalho nas mesmas peças** (`Header`, `Shell`, `App`, `Sidebar` com `UsageMonitor`/`YoloBanner`): estava sem commit em 2026-11-18
  e entrou em `dc7b8ea` no mesmo dia; em 2026-11-19 `ui/src` e `src-tauri` estão limpos. O Dia 3 parte de um estado commitado.
- **Texto do Core com "Runtimes screen":** mantido de propósito (A6).
- **Alternativas rejeitadas:** (a) árvore achatada de 15 itens na barra: reintroduz o excesso que o WIT-25 removeu (D1, F5);
  (b) manter Configuration como está e só mover Runtimes: não cria Control nem resolve Projects; (c) chamar a área de "Work": foge dos
  nomes pedidos e a colisão com o seletor do rodapé não existe.

## Implementação (Dia 3, 2026-11-19)

Implementado como decidido, com estes desvios (relatório: `Planning/sprint-simplificação/S14-D3-relatorio.md`):

1. **Sem a constante `NAVIGATION = "areas" | "legacy"`.** Manter a barra antiga viva exigiria a página Settings inteira de volta. O
   caminho de retorno é reverter o commit: a rota é só da janela e versionada (`v1:`), então nada precisa de migração.
2. **`PageNav` fica coluna de 176 px em toda largura** (sem faixa de abas abaixo de 1160). A garantia de 480 px vale pelo trilho de
   56 px abaixo de 900: 760 − 56 − 176 = 528. O Console sobrepõe a página abaixo de 1160 e ganhou um botão próprio de fechar.
3. **`RETIRED_NAMES` não foi criado:** nenhum código o consumiria. Os nomes retirados só aparecem na documentação e nos testes que
   afirmam a ausência.
4. **`SettingsView` não foi dividido em componentes:** recebe `page` e cada `Section` diz em qual página aparece (`shown`). O
   gravador continua único (`saveSettings(automatic, model)`).
5. **Adiado para o Dia 4:** o grupo "Task verification" em Approvals (e o badge de Control contando tarefas aprováveis), o tipo
   `PageState` comum e o texto "Connect a project first" em Tasks. **Resolvido no Dia 4 (ADR 0045):** o grupo e o badge entraram;
   `PageState` foi descartado; "Connect a project first" passou ao Dia 5.
6. `navigate` aceita `PageId` e os 12 valores antigos de `Screen` (`pageOf` / `LEGACY_SCREEN`); `Screen` agora vive em `navigation.ts`.

## Apêndice — contrato (`apps/desktop/ui/src/navigation.ts`)

Verificado com `tsc --strict` (TypeScript 7.0.2) e contra o tipo `Screen` real: os 12 valores estão no mapa, as 15 páginas estão em
exatamente uma área.

```ts
export type AreaId = "workspace" | "activity" | "control" | "extensions" | "settings";

export type PageId =
  | "workspace/agents" | "workspace/tasks" | "workspace/projects"
  | "activity/processes"
  | "control/approvals" | "control/permissions"
  | "extensions/mcp" | "extensions/skills" | "extensions/hooks" | "extensions/behaviours"
  | "settings/general" | "settings/runtimes" | "settings/models" | "settings/account" | "settings/apps";

/** A destination. It carries no action and no decision: opening a route never changes anything in the Core. */
export interface Route {
  page: PageId;
  /** An element of the page to bring into view (an id), when the page is long. */
  anchor?: string;
}

export interface AreaSpec {
  id: AreaId;
  label: string;
  /** In sidebar order; the first one opens when the area is chosen for the first time in a window. */
  pages: readonly PageId[];
}

export type LegacyScreen =
  | "agents" | "tasks" | "approvals" | "processes" | "runtimes" | "apps"
  | "mcp" | "skills" | "hooks" | "behaviours" | "projects" | "settings";

export const LEGACY_SCREEN = {
  agents: "workspace/agents", tasks: "workspace/tasks", projects: "workspace/projects",
  processes: "activity/processes", approvals: "control/approvals",
  mcp: "extensions/mcp", skills: "extensions/skills", hooks: "extensions/hooks", behaviours: "extensions/behaviours",
  settings: "settings/general", runtimes: "settings/runtimes", apps: "settings/apps",
} as const satisfies Record<LegacyScreen, PageId>;

/** Names that were once in the sidebar and have no screen. They map to the page that holds what is real of them. */
export const RETIRED_NAMES = {
  context: "workspace/projects", resources: "activity/processes", events: "activity/processes", tools: "extensions/mcp",
} as const satisfies Record<string, PageId>;

export const AREAS = [
  { id: "workspace", label: "Workspace", pages: ["workspace/agents", "workspace/tasks", "workspace/projects"] },
  { id: "activity", label: "Activity", pages: ["activity/processes"] },
  { id: "control", label: "Control", pages: ["control/approvals", "control/permissions"] },
  { id: "extensions", label: "Extensions",
    pages: ["extensions/mcp", "extensions/skills", "extensions/hooks", "extensions/behaviours"] },
  { id: "settings", label: "Settings",
    pages: ["settings/general", "settings/runtimes", "settings/models", "settings/account", "settings/apps"] },
] as const satisfies readonly AreaSpec[];

export function areaOf(page: PageId): AreaId {
  return page.split("/")[0] as AreaId;
}

/** Window-scoped memory of the last page (session storage, like the selected agent). A value it cannot read is ignored. */
export const ROUTE_KEY = "cortex.route";
export const ROUTE_VERSION = "v1";

export function parseRoute(stored: string | null): PageId | null {
  if (stored === null || !stored.startsWith(`${ROUTE_VERSION}:`)) return null;
  const page = stored.slice(ROUTE_VERSION.length + 1);
  const known = AREAS.flatMap((area) => area.pages as readonly PageId[]);
  return (known as readonly string[]).includes(page) ? (page as PageId) : null;
}

export type PageState =
  | { kind: "loading" }
  | { kind: "empty"; say: string; fix?: Route }
  | { kind: "blocked"; say: string; fix?: Route }
  | { kind: "error"; error: unknown }
  | { kind: "ready" };
```

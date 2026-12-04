# S14 · Dia 3 — Relatório da implementação da navegação

Data: 2026-11-19. Branch `feat/s14-d3-navigation-areas` (a partir de `dc7b8ea`). Linear: WIT-37. Decisão: ADR 0044 (agora **aceito**, com a seção
"Implementação" que lista os desvios). Só a UI do desktop e a documentação mudaram: nenhum código Rust, IPC, CLI, MCP, KEV-4B,
modelo ou integração.

## 1. Resultado

A janela tem cinco áreas. A barra principal lista **Workspace, Activity, Control, Extensions**; **Settings** é o primeiro item do
rodapé (no lugar da engrenagem). Uma área com mais de uma página mostra as páginas numa segunda coluna (`PageNav`, a antiga
`SettingsNav` generalizada). A área e a página atuais têm `aria-current="page"`, e o `h1` do cabeçalho é o nome da página e recebe o
foco quando a página é aberta pela navegação.

| Área | Páginas |
| --- | --- |
| Workspace | Agents, Tasks, Projects |
| Activity | Processes (sem coluna de páginas) |
| Control | Approvals, Permissions |
| Extensions | MCP, Skills, Hooks, Behaviours |
| Settings | General, Runtimes, Models, Account, Apps |

Cada página está em exatamente uma área (teste de contrato). Nenhuma entrada duplicada: Projects, Runtimes e Apps saíram da barra
principal; Configuration deixou de existir.

## 2. Rotas migradas e compatibilidade

Não há URL nem deep link externo (D1/D2: sem plugin de deep link, bandeja, atalho global ou argumento de linha de comando; CLI e MCP
não abrem telas). As "rotas" são chamadas internas a `navigate`.

| Antes (`Screen`) | Agora (`PageId`) | Como continua funcionando |
| --- | --- | --- |
| `agents`, `tasks`, `projects` | `workspace/agents`, `workspace/tasks`, `workspace/projects` | `navigate` aceita os dois formatos (`pageOf` / `LEGACY_SCREEN`) |
| `processes` | `activity/processes` | idem; `runFix("open-processes")` inalterado |
| `approvals` | `control/approvals` | idem; `Notices` › Review inalterado |
| `settings` (Automatic Decisions, YOLO) | `control/permissions` | seções movidas inteiras, mesmo diálogo de confirmação do YOLO |
| `mcp`, `skills`, `hooks`, `behaviours` | `extensions/*` | idem; `runFix("open-mcp")` e o botão de Collaboration inalterados |
| `settings` (restante) | `settings/general` | o id antigo `settings` aponta aqui |
| `settings` (Default Model + roteador) | `settings/models` | só leitura do roteador; o interruptor fica em Permissions |
| `settings` (My Account) | `settings/account` | `AccountMenu` › Manage account e `GettingStarted` abrem a página; o `setTimeout` da âncora saiu |
| `runtimes` | `settings/runtimes` | `runFix`, `guideAction`, CliTour e o redirecionamento da primeira execução apontam aqui |
| `apps` | `settings/apps` | |

Pontos de entrada internos conferidos: `runFix` (3), `Notices` › Review, `guideAction`, primeira execução, `GettingStarted`
(Settings e Tasks), `AccountMenu`, `SidePanel` › View all tasks, `Tour` (passos e `data-tour` novos: `area-<id>` nas áreas, o
`PageId` nos itens de página). As mensagens do Core que dizem "Runtimes screen" continuam verdadeiras (A6).

**Estado persistido:** antes, nada de navegação era guardado. Agora a página fica em `sessionStorage` (`cortex.route`, valor
`v1:<PageId>`), só na janela. Valor ausente, de outra versão, desconhecido ou forjado (`v1:constructor`) é ignorado e abre
Workspace › Agents. A primeira execução (CLIs nunca configurados) vence a memória. A troca de workspace apaga a memória. Nada mudou
no Core (`get_preferences`), no agente selecionado nem no tema: não há migração em nenhum sentido.

## 3. Permissões e acesso

- Nenhuma rota carrega ação. Abrir Control, Approvals, Permissions ou MCP não decide nada (teste: `decideApproval` e
  `decideAuthorization` não são chamados ao navegar).
- Os badges só contam: Control = pedidos de permissão esperando (também em Approvals); Extensions = autorizações MCP pendentes
  (também em MCP). O nome acessível diz o que contam ("Control 2 pending approval requests").
- Automatic Decisions e YOLO estão juntos em Control › Permissions com os textos de risco e o diálogo de antes. Models mostra o
  roteador, diz se o interruptor está ligado e leva a Permissions; não grava `automatic_decisions`. As duas páginas usam o mesmo
  `saveSettings(automatic, model)`.
- Nenhuma página some por falta de acesso: os estados bloqueados de hoje (MCP desligado, Runtimes sem CLI, Account sem login)
  continuam dentro das páginas, com as mesmas ações.

## 4. Telas estreitas (verificado em navegador)

Renderizei a UI real com o `FakeCore` dos testes (Vite + painel de navegador, arquivos temporários já removidos) a 1280, 1160, 900 e
760 px:

| Largura | Resultado observado |
| --- | --- |
| 1280 | Console aberto ao lado; cabeçalho "New agent" + "Hide console" inteiros |
| 1160 | Console fechado ao abrir; aberto, fica ao lado e o cabeçalho cabe |
| 900 | Console sobrepõe a página pela direita, com botão próprio de fechar |
| 760 | Barra vira trilho de 56 px (ícones, badges, dicas); página com 528 px; foco no `h1`; rota lembrada |

O cabeçalho agora põe as ações da página e por último o botão do Console; título e contagem encolhem com reticências. O indicador
de uso saiu do cabeçalho para o bloco do workspace no rodapé (some no trilho abaixo de 900 px).

## 5. Verificações

| Verificação | Resultado |
| --- | --- |
| `tsc --noEmit` (`apps/desktop/ui`) | limpo |
| Vitest completo (`apps/desktop/ui`) | **1134 passam, 3 falham** (1137, 247 suítes). As 3 são `agentCardResize.test.tsx`, já falhando antes do Dia 1 (D1, seção 4) |
| `npm run build` (`apps/desktop/ui`) | ok |
| `npm run generate` + `npm run check` (`apps/docs`) | ok: 7 páginas, 426 referências locais |
| Captura em 4 larguras (seção 4) | ok, com a ressalva abaixo |
| Rust | não rodado: nenhum arquivo Rust mudou |

Testes novos ou reescritos: `navigation.test.tsx` (contrato: 15 páginas em uma área cada, os 12 `Screen` com destino, `parseRoute`;
cada página alcançável e marcada; última página por área; foco; recarga; rota ilegível; primeira execução; badges sem decisão;
Console fechado abaixo de 1280), `sidebar.test.tsx`, `pageNav.test.tsx` (ex-`settingsNav`), `settings.test.tsx` (as quatro páginas),
`workspace.test.tsx` (troca de workspace apaga a rota), `headerActions.test.tsx` (Console por último). Os demais só trocaram o
caminho de navegação pelo helper `openPage` (`renderApp.tsx`).

**Não verificado:** a janela real do Tauri/WebView2 (barra de título, regiões de arrasto, controles da janela). O teste visual foi
no navegador, sem `desktopWindow`.

## 6. Arquivos

- Novo: `apps/desktop/ui/src/navigation.ts`.
- Renomeados: `SettingsNav.tsx` → `PageNav.tsx`, `SettingsNav.module.css` → `PageNav.module.css`, `settingsNav.test.tsx` → `pageNav.test.tsx`.
- UI: `App.tsx`, `Shell.tsx`, `Shell.module.css`, `Sidebar.tsx`, `Sidebar.module.css`, `Header.tsx`, `Header.module.css`,
  `SettingsView.tsx`, `SidePanel.tsx`, `SidePanel.module.css`, `AccountMenu.tsx`, `AccountMenu.module.css`, `UsageMonitor.tsx`,
  `UsageMonitor.module.css`, `Tour.tsx`, `onboarding/tour.ts`.
- Testes: `setup.ts` (janela de 1280 px), `renderApp.tsx` (`openPage`), e os arquivos citados na seção 5 mais `account`,
  `approvals`, `cliTour`, `collaboration`, `gettingStarted`, `github`, `mcp`, `policies`, `processes`, `projects`,
  `repositoryPanel`, `runtimes`, `sidePanel`, `skills`, `theme`, `tour`, `yolo`.
- Documentação: `docs/adr/0044-…md` (status e seção "Implementação"), `docs/user-guide.md`, `docs/reference.md`, `docs/installation.md`, `README.md`.

## 7. Riscos e bloqueios

- **Desvios do ADR** (seção "Implementação" do ADR 0044): sem a constante `legacy` (retorno = reverter o commit), `PageNav` sem
  faixa de abas, `RETIRED_NAMES` não criado.
- **Dois cliques** para Agents/Tasks vindo de outra área; mitigado pela última página por área.
- **Trilho abaixo de 900 px:** o caminho do workspace e o indicador de uso ficam escondidos; a linha da conta mostra só a foto.
- **Árvore:** os arquivos `graft/` e `graphify-out/` modificados não são deste trabalho e não foram commitados.
- **Bloqueios:** nenhum.

## 8. Inventário para o Dia 4: o que ainda não funciona de ponta a ponta

Estado após o Dia 3. "Confirmado" = visto no código ou em teste; "Desconhecido" = sem execução real nesta sprint.

| Área › Página | Lacuna | Tipo | Origem |
| --- | --- | --- | --- |
| Control › Approvals | A aprovação de verificação de tarefa só existe na linha da tarefa; falta o grupo "Task verification" e o badge de Control não conta essas tarefas | Confirmado; adiado do D3 | ADR 0044 §2, §5 |
| Workspace › Tasks | Sem coluna de projeto/agente, sem filtro; objetivo RUNNING no Console com tarefa READY | Confirmado | D1 §4 Tasks |
| Workspace › Tasks | "No project yet. Add an agent first" (`NewTaskDialog`) não leva a Projects; o ADR pede "Connect a project first" com rota | Confirmado; adiado do D3 | ADR 0044 §8 |
| Workspace › Tasks | Resultado, evidência, repositório e aprovação de uma execução real | Desconhecido | D1 §4 Tasks |
| Workspace › Agents | Iniciar/parar/reiniciar/pausar com processo real do CLI | Desconhecido | D1 §4 Agents |
| Workspace › Agents | `agentCardResize.test.tsx` (3) procura um botão "Resize alpha" que não existe | Confirmado, teste desatualizado | D1 §4 Agents |
| Activity › Processes | Só leitura; não mostra o limite `resources.max_active_processes` | Confirmado | D1 §4 Processes |
| Extensions › MCP | Com o token desligado, Copy token/Regenerate seguem habilitados e o token é revelado | Confirmado, a avaliar (permissões) | D1 §4 MCP |
| Extensions › MCP | Sem interruptor do servidor nem da porta; servidor desligado só se resolve editando `config.json` | Confirmado | D1 §4 MCP |
| Extensions › Hooks, Behaviours | Só leitura; "Refresh" não relê o arquivo (lido ao iniciar) | Confirmado | D1 §4 |
| Extensions › Skills | Efeito de habilitar uma skill numa execução real | Desconhecido | D1 §4 Skills |
| Settings › Runtimes | Instalação real e estado final do OpenCode | Desconhecido | D1 §4 Runtimes |
| Settings › Models | Roteador só leitura; KEV-4B ~40 s por pergunta nesta máquina | Confirmado | ADR 0030 |
| Settings › Account | Login depende de Google/GitHub habilitados no servidor; repositórios GitHub dependem de um GitHub App ainda não registrado (`github.not_configured`) | Confirmado | ADR 0041 |
| Settings › Apps | Instalação dos apps (rede) | Desconhecido | D1 §4 |
| Todas | Tipo `PageState` comum (loading/empty/blocked/error) não implementado; cada página trata seus estados | Confirmado; adiado do D3 | ADR 0044 §8 |
| Janela | Barra de título, arrasto e controles da janela com a navegação nova, no WebView2 real | Não verificado | este relatório §5 |
| Sem página | Context, Resources, Events, Tools: retirados por decisão (ADR 0044 §10); não são falhas | Decisão | ADR 0044 |

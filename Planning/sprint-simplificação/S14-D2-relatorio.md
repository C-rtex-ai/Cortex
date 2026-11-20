# S14 · Dia 2 — Relatório da arquitetura de navegação

Data: 2026-11-18. Decisão completa: [`docs/adr/0044-arquitetura-de-navegacao-em-cinco-areas.md`](../../docs/adr/0044-arquitetura-de-navegacao-em-cinco-areas.md)
(status **proposto**). Este relatório é o handoff: o que foi decidido, a evidência, o que foi verificado e o que o Dia 3 implementa.
Nenhum código do produto foi alterado. Revisado em 2026-11-19 contra o código atual (seção 5).

## 1. Arquitetura decidida (resumo)

Cinco áreas na barra principal, quinze páginas dentro delas, uma rota por página e nenhum roteador de URL:

| Área | Páginas |
| --- | --- |
| Workspace | Agents, Tasks, Projects |
| Activity | Processes |
| Control | Approvals, Permissions |
| Extensions | MCP, Skills, Hooks, Behaviours |
| Settings | General, Runtimes, Models, Account, Apps |

Regras que valem para tudo: rota não carrega ação nem decisão; a página nunca some por falta de acesso (mostra o bloqueio e a
ação que resolve); a última página de cada área é lembrada só na janela (`sessionStorage`, `cortex.route`, `v1:`); a tela principal
nunca fica abaixo de 480 px; permissões continuam sendo decididas só pelo usuário, nas mesmas telas e com os mesmos diálogos.

## 2. Ajustes ao mapeamento do prompt, com a evidência

| # | Ajuste | Evidência no repositório |
| --- | --- | --- |
| A1 | Projects entra em Workspace (**aprovado por você**) | `Settings › Projects › Connect folder…` é o passo 1 do fluxo; é a única tela de "contexto" real (ADR 0039) |
| A2 | Events sem página | `events.rs` encaminha ~40 tipos só para reler listas; sem histórico; Activity = Processes |
| A3 | Tools e Resources sem página | 35 tools do servidor MCP sem listagem para a UI (`user-guide.md:201`); só `resources.max_active_processes` em `config.json` |
| A4 | "Automatic Decisions" inteira em Permissions | uma flag, dois efeitos: `approvals.rs:204` e `model_routing.rs:76`; `update_settings` grava junto com `default_model` |
| A5 | Apps em Settings | instala outros produtos; fora do fluxo e das cinco áreas. **Aprovado por você**, reversível |
| A6 | Runtimes mantém o nome | `setup.rs:1208` e `claude-code/lib.rs:228` dizem "Runtimes screen"; 13 arquivos de teste o citam |

Descartado por evidência: renomear a área "Workspace". O seletor do rodapé ("WORKSPACE", ADR 0017) escolhe *qual* workspace está em
uso; a área mostra o conteúdo dele.

## 3. Tabela de migração atual → alvo

| Hoje | `Screen` | Alvo |
| --- | --- | --- |
| Agents | `agents` | Workspace › Agents |
| Tasks | `tasks` | Workspace › Tasks |
| Configuration › Projects | `projects` | Workspace › Projects |
| Processes | `processes` | Activity › Processes |
| Approvals | `approvals` | Control › Approvals (+ grupo "Task verification") |
| Settings › Automatic Decisions, YOLO | `settings` | Control › Permissions |
| Configuration › MCP / Skills / Hooks / Behaviours | `mcp`, `skills`, `hooks`, `behaviours` | Extensions › as mesmas |
| Settings (restante) | `settings` | Settings › General |
| Runtimes | `runtimes` | Settings › Runtimes |
| Settings › Default Model (+ estado do roteador) | `settings` | Settings › Models |
| Settings › My Account | `settings` | Settings › Account |
| Apps | `apps` | Settings › Apps |
| Context, Resources, Events, Tools | (removidos no WIT-25) | sem página; `RETIRED_NAMES` mapeia para a página que tem o conteúdo real |

Os 12 valores de `Screen` estão cobertos (verificação na seção 5).

## 4. Pontos de entrada, persistência e compatibilidade (o que foi mapeado)

- **Externos:** nenhum. Sem deep link, bandeja, menu, atalho global ou argumento de linha de comando no desktop; um único
  plugin Tauri (`dialog`); janela única (`minWidth` 760). `cortex` (CLI) e o servidor MCP não abrem telas.
- **Internos (a preservar):** `runFix` (3 destinos), `Notices` › Review, `guideAction`, `startup` (primeira execução), `GettingStarted`,
  `AccountMenu` › Manage account (âncora com `setTimeout`), `SidePanel` › View all tasks, `Tour` (7 passos com `data-tour`).
  Tabela com origem e destino na seção 11 do ADR.
- **Persistido hoje:** agente selecionado (`sessionStorage`), tema (`localStorage`), preferências no Core. **Navegação: nada.** A rota
  nova é só da janela, versionada e ignorada se ilegível: não há migração em nenhum sentido.
- **Texto do Core:** duas mensagens dizem "Runtimes screen" e continuam verdadeiras.
- **Testes que definem a decisão antiga** (reescrever): `navigation.test.tsx`, `sidebar.test.tsx`, `settingsNav.test.tsx`. Eles exigem
  "exatamente cinco" itens, no máximo onze destinos e a **ausência** de "EXTENSIONS", "MCP", "Skills", "Hooks", "Behaviours" e
  "Projects" na barra principal. A constante `MAIN` deles não inclui Apps: o sexto item nunca foi verificado.

## 5. Verificações executadas

| Verificação | Resultado |
| --- | --- |
| Contrato do apêndice do ADR com `tsc --strict` (TypeScript 7.0.2, `--ignoreConfig`) | sem erros |
| Mapa `LEGACY_SCREEN` contra o tipo `Screen` real de `Sidebar.tsx` (script que lê o arquivo) | os 12 valores presentes, nenhum a mais; 15 páginas, cada uma em exatamente uma área; todo destino é página |
| Leitura do código para cada afirmação do ADR (`Shell`, `Sidebar`, `SettingsNav`, `Header`, `AccountMenu`, `tauri.conf.json`, `capabilities`, `Cargo.toml`, `approvals.rs`, `model_routing.rs`, `setup.rs`, docs) | confirmadas; linhas citadas no ADR |
| Contagem de dependência dos testes por rótulo (grep) | números no ADR, seção 12 |
| Revisão de 2026-11-19: citações do ADR contra o código atual (`Screen` com 12 valores, `useState<Screen>("agents")` em `Shell.tsx:68`, `approvals.rs:204`, `model_routing.rs:76`, `setup.rs:1208`, `claude-code/lib.rs:228`, `minWidth` 760, plugins Tauri, larguras 200 / 176 / `clamp(280px, 26vw, 360px)`, linhas de `user-guide`, `README`, `installation`, `reference`) | todas confirmadas. Achado: a 1100 px com o Console ao lado a tela principal teria 438 px (< 480); limite movido para 1160 (482 px) no ADR |
| `tsc --noEmit` (`apps/desktop/ui`), 2026-11-19 | limpo |
| Vitest completo (`apps/desktop/ui`), 2026-11-19, HEAD `dc7b8ea` | 1125 passam, 3 falham, 67 arquivos: as 3 são `agentCardResize.test.tsx` (já falhavam antes do Dia 1) |
| Testes Rust | não reexecutados: nenhum código Rust mudou |

Não verificado: o comportamento visual das faixas de largura da seção 7 do ADR (é especificação; nada foi implementado ou renderizado).

## 6. O que o Dia 3 implementa (componentes e contratos)

Contrato novo, texto no apêndice do ADR:

1. **`src/navigation.ts`**: `AreaId`, `PageId`, `Route`, `AREAS`, `LEGACY_SCREEN`, `RETIRED_NAMES`, `areaOf`, `parseRoute`, `PageState`, `ROUTE_KEY`.
   Teste de unidade que importa `Screen` de `Sidebar.tsx` e falha se um valor ficar sem destino.
2. **`windowMemory.ts`**: guardar e ler `cortex.route` (reaproveita `recall`/`remember`).
3. **`Shell.tsx`**: estado `PageId`; `navigate(PageId | Screen)`; registro `PAGES` no lugar da cadeia de 12 ramos; mapear `runFix`, `guideAction`, `startup`;
   foco no `h1`; padrão do Console por `window.innerWidth ≥ 1280`.
4. **`Sidebar.tsx`**: 5 áreas, Settings no rodapé, badges (Control, Extensions), bloco do workspace com o `UsageMonitor`.
   **`SettingsNav.tsx` → `PageNav.tsx`** (coluna de 176 px, ou abas abaixo de 1100 px).
   Constante `NAVIGATION = "areas" | "legacy"`: o caminho de retorno até o passo 6.
5. **`Header.tsx`**: ordem das ações, truncamento do título, `UsageMonitor` fora do cabeçalho.
6. **`SettingsView.tsx`** dividido em seções reutilizáveis e quatro páginas: General, Permissions, Models, Account.
   `saveSettings(automatic, model)` segue como único gravador.
7. **`ApprovalsView.tsx`**: grupo "Task verification" com `isApprovable` e `approveTask`.
8. **`onboarding/tour.ts`, `Tour.tsx`, `AccountMenu.tsx`**: destinos novos; `data-tour` por área; remover o `setTimeout` da âncora.
9. **CSS**: `Shell`, `Sidebar`, `PageNav`, faixas 1280 / 1160 / 900 / 760 do ADR.
10. **Testes e docs**: reescrever os três arquivos da seção 4; ajustar consultas dos 13 que citam rótulos; atualizar `docs/user-guide.md`
    (21, 29, 33, 166, 204, 239, 283–284), `README.md:36`, `docs/installation.md:74`, `docs/reference.md` (843–862); regenerar `apps/docs/generated/*`.

Ordem e reversão: seis passos, cada um um commit (seção 13 do ADR).

## 7. Riscos e bloqueios

- **Árvore:** o trabalho de `Header.tsx`, `Shell.tsx`, `App.tsx` e do rodapé da barra (indicador de uso, YOLO, snapshots) entrou em
  `dc7b8ea` (2026-11-18 15:33). Em 2026-11-19 `ui/src` e `src-tauri` estão limpos: o Dia 3 pode começar do HEAD. Seguem sem commit só
  este relatório, o ADR 0044, a evidência do Dia 1 e o zip de recuperação.
- **O WIP restaurado no Dia 1** (25 arquivos) está no commit acima; a suíte completa foi rodada em 2026-11-19 (seção 5).
- **Quinze páginas** contra o limite antigo de onze destinos: justificado no ADR (14), mas é uma decisão de produto.
- **A especificação de largura** (faixas) nunca foi renderizada. O primeiro passo visual do Dia 3 deve ser uma captura a 760, 900, 1160 e 1280.
- **Bloqueios:** nenhum. A1 e A5 foram aprovados em 2026-11-18. Ficou como padrão do Dia 3, sem pergunta: a área Settings no rodapé, no lugar da engrenagem (reversível).

## 8. Arquivos criados ou alterados

- `docs/adr/0044-arquitetura-de-navegacao-em-cinco-areas.md` (novo)
- `Planning/sprint-simplificação/S14-D2-relatorio.md` (este arquivo)

Nenhum outro arquivo do repositório foi alterado nesta sessão. Os scripts de verificação (contrato `.ts`, `check.py`) ficaram no
scratchpad, fora do repositório; o contrato completo está no apêndice do ADR.

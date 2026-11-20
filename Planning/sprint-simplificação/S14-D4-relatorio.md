# S14 · Dia 4 — Relatório: funcionalidades incompletas

Data: 2026-11-20. Branch `feat/s14-d4-incomplete-features` (a partir de `feat/s14-d3-navigation-areas`, `8c5aec9`). Linear: WIT-38.
Decisão registrada: [ADR 0045](../../docs/adr/0045-funcionalidades-incompletas-decisoes-do-dia-4.md). Só a UI do desktop e a documentação
mudaram: nenhum código Rust, comando IPC, CLI, roteamento KEV-4B, orquestração ou armazenamento.

## 1. Premissa do prompt que não se confirma

O prompt trata Context, Resources, Events e Tools como funcionalidades incompletas que aparecem como disponíveis. Reconfirmado no
código: **nenhuma tem página, comando IPC ou dado na janela** (saíram no WIT-25; D1 seção 4; ADR 0044 seção 10). Não há botão ativo que
falhe: o que faltava era não prometê-las. A ação segura é manter fora, com motivo e próximo passo. Isso diverge da linha "Events: integre à
Activity" do prompt; a primeira versão deste relatório mantinha Events fora, porque a página só mostraria eventos da janela aberta (sem
histórico) e porque expor o `payload` exige decidir o que redigir. **Você pediu a página** e ela foi criada nesses limites (seção 2).
Context, Resources e Tools seguem fora.

## 2. Por área: ação, evidência, limitações

| Área | Ação | Evidência | Limitação |
| --- | --- | --- | --- |
| Context | Retirada mantida; Projects é o contexto. Doc corrigida ("remover projeto" existe) | `ProjectsView.tsx:449` (Remove project); `docs/user-guide.md` seção 10; teste `sidebar.test.tsx` afirma a ausência | Gerenciador de contexto é módulo novo |
| Resources | Mantida indisponível | `ProcessSlots::limit()/in_use()` existem no Core (`resource.rs:59,63`), nenhum DTO os leva à UI (busca em `src-tauri/src`) | "N de 6" exige DTO novo |
| Events | **Criada: Activity › Events** (por pedido do usuário). Últimos 200 eventos que o Core encaminha à janela, desde que ela abriu; hora, o que aconteceu, agente e tarefa por nome; Show details com tipo e correlation id; Clear; estados vazio, sem canal e no limite. **Não guarda o `payload`** | `events.test.tsx` (6 testes: lista e ordem, nomes, payload sensível ausente, coleta com outra página aberta e Clear sem chamar o Core, limite de 200, assinatura falha); captura no navegador (FakeCore): lista, "Task failed" em destaque, nota do limite, sem erro no console | Não é histórico: nada antes de a janela abrir, nada fora de `is_forwarded`, recarregar zera. Histórico persistente com redaction é módulo novo |
| Tools | Mantida indisponível | `crates/cortex-mcp/src/tools.rs` sem item `pub` de listagem; desktop depende de `cortex-bootstrap`, não de `cortex-mcp` | Comando IPC novo para listar |
| Runtimes | Verificada, sem alteração | Vitest: `runtimes`, `firstRunChecklist`, `cliTour`, `navigation`, `gettingStarted` passam na suíte completa; `runFix`, `guideAction` e a primeira execução apontam para Settings › Runtimes (D3 seção 2) | Instalação real e estado final do OpenCode sem execução ao vivo; "Checking…" é estado do Core |
| Approvals | **Corrigida e integrada**: grupo "Task verification" com Approve, Retry, Cancel; contador de Control, de Approvals e "N waiting" somam permissões e tarefas | 4 testes novos em `approvals.test.tsx`; captura no navegador (FakeCore): fila, evidência, botões, contador 2 | Decisão real com tarefa verificada por modelo não exercida (exige execução com custo) |
| MCP | **Corrigida**: Copy token e Regenerate desabilitados com o token desligado, com motivo. Interruptor do servidor e porta mantidos indisponíveis | 1 teste novo e 1 ajustado em `mcp.test.tsx`; no navegador: `disabled=true` e `title` presentes; servidor recusa o token desligado (`credentials.rs:66`, `mcp.rs:734` espera 401) | Interruptor/porta exigem comando novo; segue `mcp.enabled`/`mcp.port` + reinício, dito na página |
| Behaviours (Extensions) | Refresh removido (não relia nada) | `headerActions.test.tsx` novo caso; `refresh` segue na abertura da página e na troca de agente | — |

## 3. Arquivos

- UI: `components/ApprovalsView.tsx`, `ApprovalsView.module.css`, `McpView.tsx`, `Shell.tsx`, `taskView.ts` (`approvableTasks`);
  Events: `state/EventsProvider.tsx`, `components/EventsView.tsx`, `EventsView.module.css`, `App.tsx`, `navigation.ts` (`activity/events`).
- Testes: `test/approvals.test.tsx` (+4), `test/mcp.test.tsx` (+1, 1 ajustado), `test/headerActions.test.tsx` (Behaviours sem Refresh),
  `test/events.test.tsx` (novo, 6), `test/navigation.test.tsx` (16 páginas), `test/agentsStore.test.tsx` (7 → 8 assinaturas),
  `test/renderApp.tsx` (`openPage` não tem mais área de uma página só).
- Documentação: também `README.md` (Events).
- Documentação: `docs/adr/0045-…md` (novo), `docs/adr/0044-…md` (item 5 resolvido), `docs/user-guide.md`, `docs/reference.md`.

## 4. Verificações

| Verificação | Resultado |
| --- | --- |
| `tsc --noEmit` (`apps/desktop/ui`) | limpo |
| Vitest completo (`apps/desktop/ui`) | **1146 passam, 3 falham** (1149; era 1134 + 3 no Dia 3). As 3 são `agentCardResize.test.tsx`, já falhavam antes do Dia 1. A página Events mudou a contagem de assinaturas de evento em `agentsStore.test.tsx` (7 → 8), ajustada |
| `npm run build` (`apps/desktop/ui`) | ok |
| `npm run generate` + `npm run check` (`apps/docs`) | ok: 7 páginas, 426 referências locais |
| Navegador (FakeCore, 1280×800): Approvals, MCP e Events | ok; sem erros no console. Arquivos temporários de preview removidos |
| Rust direcionado (árvore real, `CARGO_PROFILE_DEV_BUILD_OVERRIDE_OPT_LEVEL=1`): `cortex-bootstrap --test mcp` | 34 passam (inclui `the_user_token_is_sealed_off_until_turned_on_and_retired_by_a_new_one`, 401 com o token desligado) |
| `cortex-application --lib routing` / `orchestration` | 11 / 75 passam. Não rodei o KEV-4B ao vivo nem as suítes completas de Rust: nenhum `.rs` mudou, então isto é evidência de que o estado atual compila e passa, não de efeito do Dia 4 |
| `git diff` | nenhum `.rs`, `Cargo.*` ou arquivo de IPC alterado |

## 5. Migrações e compatibilidade

Nada a migrar: sem mudança de dados, armazenamento, IPC, CLI ou MCP. A rota da janela (`cortex.route`) não mudou. Elemento retirado da
interface: o botão Refresh de Behaviours. Reversão: reverter o commit.

## 6. Riscos e bloqueios

- **Janela real do Tauri/WebView2 não verificada** (como no Dia 3): a verificação visual foi no navegador com o FakeCore.
- **Approve/Retry/Cancel em Approvals não foram exercidos contra o Core real**: os testes usam o `FakeCore`. Os comandos são os mesmos da
  linha em Tasks; a regra de quem pode aprovar continua no Core (ADR 0020).
- **Árvore:** `graft/` e `graphify-out/` modificados e `evidence-d1/`, `recovery-wip-*` não são deste trabalho.
- **Bloqueios:** nenhum.

## 7. Estado para o Dia 5 (fluxo principal)

| Item | Estado |
| --- | --- |
| Approvals reúne permissões e verificação de tarefa | Feito (Dia 4). Falta ligar cada permissão à tarefa que a pediu (só há o nome do agente) |
| "Connect a project first" em Tasks e escolha de projeto como passo | **Para o Dia 5** (hoje: "No project yet. Add an agent first") |
| Tasks sem coluna de projeto/agente, sem filtro; objetivo RUNNING com tarefa READY | **Para o Dia 5** |
| Iniciar o agente e criar a tarefa de uma vez | **Para o Dia 5** (D1 seção 8, item 7) |
| Execução e revisão de resultado com modelo real | **Desconhecido**: precisa de uma rodada real com modelo barato e autorização de custo |
| 3 testes de `agentCardResize` | **Para o Dia 6** |
| `PageState` comum | Descartado (ADR 0045) |
| Context, Resources, Tools | Fora da janela por decisão; próximos passos no ADR 0045 |
| Events | Activity › Events existe, só da janela aberta. Quem precisar de histórico depende de registro persistente com redaction (módulo novo) |

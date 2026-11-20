# S14 · Dia 5 — Relatório: fluxo principal (projeto, tarefa, execução, revisão)

Data: 2026-11-20 · Branch: `feat/s14-d5-main-flow` (a partir de `feat/s14-d4-incomplete-features`, onde o Dia 4 foi commitado antes
como `85a4d00`) · Linear: WIT-39 · ADR: `docs/adr/0046-fluxo-principal-decisoes-do-dia-5.md`.

## 1. Decisões tomadas com o usuário (início do dia)

| Pergunta | Resposta |
| --- | --- |
| Dia 4 não commitado, mesmos arquivos do Dia 5 | Commitar o Dia 4 antes, numa commit só dele; Dia 5 em branch nova |
| Rodada real com modelo pago | Sim: Claude Code com `haiku`, pasta descartável |
| `integrate_task` no desktop | Não: só mostrar onde está o resultado do worktree |

## 2. Percurso verificado com dados reais

App real (build `target/e2e`, WebView2 via CDP), `LOCALAPPDATA` apontado para o scratchpad (dados isolados; `beta_access.json` e
`setup.json` copiados do perfil do usuário, apagados no fim), dois repositórios Git descartáveis (`demo-site`, `shop-site`).
Custo: cerca de 7 turnos `haiku` curtos (um cancelado e um interrompido pela queda simulada).

| # | Etapa | Resultado observado | Lacuna / correção |
| --- | --- | --- | --- |
| 1 | New task sem projeto | Seletor de projeto vazio; motivo só no tooltip do botão desabilitado ("No project yet. Add an agent first") | **Corrigido**: nota + **Connect folder…** (decisão 2 do ADR) |
| 2 | New agent (padrão Terminal, `haiku`) + projeto pelo "New project…" | Projeto e agente criados | — |
| 3 | Tarefa automática com Model = haiku para o agente Terminal | Ficou `READY` para sempre: `waiting.no_eligible_agent`, exclusão `routing.capability_missing` (`model_switching`). O diálogo ainda sugeria "Start Builder" | **Corrigido**: Model não aparece quando um agente Terminal pode pegar a tarefa (decisão 1) |
| 4 | Agente trocado para Structured, Start pelo Console | Tarefa despachada: `RUNNING`, "Now: Researching · step —", tentativa `auto · Builder · Claude Code · haiku (named by the task)` | — |
| 5 | Permissão (Edit) | Esperou em Control › Approvals e na linha. **O usuário**, olhando a janela, ligou o YOLO (log `yolo.enabled`, `released: 1`, 21:50:32) | Avisos de permissão continuavam na tela depois de decididos: **corrigido** (decisão 6) |
| 6 | Fim do turno, projeto sem verificação | `BLOCKED` `verification.not_configured`, no grupo "Task verification" de Approvals e na linha | O texto do agente ficava escondido num `<details>` fechado: **corrigido** (decisão 4). Texto vermelho da causa invadia o botão Approve: **corrigido** (coluna de ações) |
| 7 | Aprovação | Aprovada pelo usuário na janela (`task.human_decision`, `origin: desktop`, 21:50:48). Linha: "Evidence · approved by user (desktop)" | — |
| 8 | Revisão | Resultado (trecho), evidência, **Check the folder** = "master · 1 modified, 2 untracked", igual a `git status` (os 2 untracked são `.gitignore`/`.ignore` do hook `graft` do usuário, não do Cortex). `git diff` real: só `greet.js` | — |
| 9 | Tarefa com agente escolhido + 2 permissões (Write, Bash) | Allow pela linha da tarefa; `BLOCKED` → aprovada (pelo usuário, 18:52:46 local) | — |
| 10 | Cancelamento durante `RUNNING` | `CANCELLED` "cancelled by the user", tentativa `CANCELLED`, agente volta a `READY` | — |
| 11 | Queda do runtime (`taskkill` do `claude.exe` filho) | Tentativa `CRASHED` (`runtime.exited_unexpectedly`), tarefa volta a `READY` com `waiting.no_available_agent`, agente `CRASHED`. Após Start, tentativa 2 `COMPLETED` → `BLOCKED` | A linha dizia "Start an agent" sem botão: **corrigido** (decisão 3) |
| 12 | Após o rebuild, 2º projeto com agente Terminal | Diálogo sem campo Model para ele; com Structured + Start pelo diálogo, a tarefa rodou, permissões liberadas pela linha, "Agent said" aberto antes do Approve, aprovação pela linha, filtro por projeto, avisos decididos sumiram | — |
| 13 | Tarefa esperando agente parado | Linha com "Start Builder"; Console: "No task is running: 1 waiting to start." Cancelada em seguida (sem custo) | — |
| 14 | Fechamento | `core.stopped` no log; app e filhos encerrados | — |

Não percorrido ao vivo: tarefa **digitada num agente Terminal** (ADR 0032) — o terminal de uma pasta nova mostra o diálogo de confiança do
Claude Code, e aceitar mexeria no `~/.claude.json` do usuário; tarefa em worktree e `integrate_task` (só por testes); Automatic Decisions
com KEV-4B (router não configurado neste perfil; nenhum código de roteamento mudou).

## 3. Lacunas corrigidas (só UI)

Ver ADR 0046. Arquivos:

- `apps/desktop/ui/src/newTask.ts` — `taskModels` exige modo Structured; ação `connect-project`.
- `components/NewTaskDialog.tsx` — nota "No project yet" com Connect folder…; notas via `ReadinessNotes`.
- `components/TaskFollowUp.tsx` (+ `.module.css`) — `ReadinessNotes` (compartilhado), `WorktreeNote`.
- `components/TaskTable.tsx` (+ `.module.css`) — notas sob tarefas que esperam agente, nota de worktree, filtro e nome do projeto,
  `0 · agente/automatic`, coluna de ações maior.
- `components/TaskEvidence.tsx` — aberta quando a tarefa está `BLOCKED`.
- `components/Notices.tsx` — some o aviso de pedido já decidido.
- `components/ConsoleTasks.tsx` — linha "No task is running: …".
- Testes: `test/mainFlow.test.tsx` (novo, 12), `test/tasks.test.tsx` (2 ajustados: `0 · automatic`; evidência aberta sem clique).
- Docs: `docs/user-guide.md` (fluxo de Tasks; permissões do Claude Code structured), `docs/adr/0046-…md`.

## 4. Verificações

| Verificação | Resultado |
| --- | --- |
| `tsc --noEmit` (`apps/desktop/ui`) | limpo |
| Vitest completo | **1158 passam, 3 falham** (1161). As 3 são `agentCardResize.test.tsx`, quebradas desde antes do Dia 1 (Dia 6) |
| Mutação | sem a condição de modo em `taskModels`, os 2 testes de modelo/Terminal falham; restaurado |
| `npm run build` (UI) e `cargo build -p cortex-desktop --target-dir target/e2e` | ok |
| `npm run generate` + `npm run check` (`apps/docs`) | ok: 7 páginas, 426 referências |
| App real (seção 2) | percurso completo, 7 turnos `haiku` |
| Rust | nenhum `.rs`, `Cargo.*` ou IPC alterado; suítes Rust não rodadas (nada a provar sobre este diff) |

## 5. Riscos e bloqueios

- Uma tarefa criada por MCP com `model` para um agente Terminal continua esperando com a mensagem crua do Core ("runtime claude-code does
  not declare model_switching", enganosa: é a sessão Terminal que não troca). Só o diálogo foi corrigido.
- A tabela de Tasks exige rolagem horizontal abaixo de ~1500 px (já exigia; a coluna de ações cresceu 60 px). Em 940 px o Approve fica
  fora da vista; Approvals tem o mesmo botão.
- O New agent tem Terminal como padrão; nada mudou aí. Uma tarefa digitada num Terminal não tem texto de resultado nem troca de modelo
  (ADR 0032).
- O usuário interagiu com a janela de teste (YOLO, aprovações). As decisões estão no log com `origin: desktop`; nenhuma foi minha.
- Bloqueios: nenhum.

## 6. Para o Dia 6: cenários de regressão prioritários

1. New task sem projeto → Connect folder… → criar (seletor nativo: só manual ou com `pickedProjectFolder` no FakeCore).
2. Agente Terminal no projeto: diálogo sem Model; tarefa sem modelo é digitada no terminal e termina pelo silêncio de 15 s (ADR 0032)
   — **exige pasta já confiada no Claude Code**.
3. Tarefa automática com agente parado → Start pela nota (diálogo e linha) → `RUNNING` com progresso.
4. Permissão: aviso, linha da tarefa e Approvals; decidida num lugar some dos outros (inclusive pelo YOLO).
5. `BLOCKED` por verificação: "Agent said" visível, Approve/Retry/Cancel pela linha e por Approvals.
6. Cancelamento em `RUNNING`; queda do runtime → nova tentativa após Start.
7. Dois projetos: filtro e prefixo.
8. Os 3 testes de `agentCardResize`.

Dependem de ambiente/credenciais externas: Claude Code autenticado (assinatura) e pasta confiada para o modo Terminal; KEV-4B rodando para
Automatic Decisions; Codex/OpenCode autenticados para o mesmo percurso nesses runtimes; verificação configurada por projeto
(`config.json`) para o caminho `PASSED`; worktree + `integrate_task` (MCP) com repositório que tenha commit.

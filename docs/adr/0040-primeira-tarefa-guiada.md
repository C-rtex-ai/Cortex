# ADR 0040 — Primeira tarefa guiada: o diálogo e a linha da Task existentes, sem caminho paralelo

- **Status:** aceito (Sessão 05 do sprint de inicialização, WIT-34)
- **Data:** 2026-11-13
- **Contexto:** a pessoa precisa criar a primeira Task no projeto ativo, escolher quem a executa (modo automático ou um Agent), acompanhar a execução por fatos e revisar o resultado com evidência, sem commit automático. Ficam de fora: scheduler, runtime manager, autorização, roteador, histórico/diff e modelo de tarefas novos; GitHub, commit, PR, colaboração avançada e geração automática de objetivos.

## Diagnóstico (o que já existia)

- **Criação:** comando `create_objective` (`NewObjective`/`NewTask`, `apps/desktop/src-tauri/src/commands.rs`) chama `CortexApi::create_objective` (`orchestration.rs`), que valida Project (`project.not_found`), Agent fixado (`agent.not_found`, `task.agent_not_eligible`) e `model` contra os modelos dos runtimes com `model_switching` (`validation.invalid_objective`). `NewTask.model` já existia no host; a UI não o mandava. A saúde do runtime **não** é checada na criação: vira motivo de espera (`waiting.*`) no roteador.
- **Roteamento:** `assigned_agent_id` = modo `manual`; sem ele, o modo da política do projeto (`auto`). Agents nunca são iniciados sozinhos. O modelo de um turno: o da Task (`task`), senão Default Model, senão KEV-4B (`router`/`fallback`), só em runtime com `model_switching` (hoje Claude Code). **Esforço/reasoning não existe** em nenhum contrato (WIT-21 segue em backlog).
- **Aprovações:** fila de permissões (`list_approvals`/`decide_approval`) para runtimes com `permission_prompts`; Task `BLOCKED` por verificação → `approve_task`/`retry_task`/`cancel_task` presos ao `execution_id` visto.
- **Conclusão por evidência:** sem verificação configurada (`config.json`, só por arquivo), a Task termina `BLOCKED` com `verification.not_configured` até a aprovação de uma pessoa (ADR 0020).
- **Recuperação:** no boot, a tentativa `RUNNING` termina `CRASHED` (`recovery.cortex_restart`) e a política decide `READY`/`FAILED`; Agents com sessão viva ficam `CRASHED` até serem iniciados (ADR 0005/0022). A UI relê tudo ao montar.
- **Diff:** nada guarda os arquivos alterados por uma Task na pasta compartilhada; o handoff só tem saídas declaradas e `integration.files` é uma contagem. `integrate_task` não está no desktop.
- **Defeito encontrado:** `is_forwarded` (`events.rs`) não repassava à janela `approval.requested|decided`, `settings.changed`, `objective.paused|resumed|cancelled`, `task.reassigned|integrated` e `handoff.published`, que Approvals, Settings e Tasks já escutavam: um pedido de permissão só aparecia depois de outra releitura.

## Decisões

1. **Estender o que existe** (escolha do usuário): o diálogo New task e a linha da Task no Tasks screen; nenhuma tela ou wizard novo.
2. **Agent:** "Automatic" por padrão, ou um Worker do projeto (`assigned_agent_id`). O motivo da escolha do roteador continua no `RoutingDecision` da tentativa.
3. **Modelo só quando o Core o usa:** o campo aparece só se todo Agent que poderia pegar a Task roda em runtime com `model_switching`; as opções são `SettingsDto.models` e a primeira diz o default explícito ("Default model (sonnet)" ou "Automatic Decisions choose (KEV-4B, else sonnet)"). Um modelo escolhido para um Agent que não troca de modelo é descartado, nunca enviado. **Esforço não aparece.**
4. **Pré-checagem como aviso, não recusa** (escolha do usuário): Agent parado/pausado, nenhum Agent do projeto rodando, CLI sem login/ausente/sem resposta (`RuntimeSetupDto` + `RuntimeDto.health`), com a correção (Start/Resume pelo comando existente, ou Open Runtimes). A criação continua permitida, como no Core.
5. **Acompanhamento por fatos:** o pedido de permissão da sessão da tentativa (`agent_id` + `session_id`) aparece na linha com Allow/Deny (mesmo `decide` da tela Approvals); fase e passos do plano vêm de `agent.phase_changed|progress_changed` (`state.work`), "step —" quando não há passos; nada é mostrado antes do primeiro relato.
6. **Revisão sem commit:** a evidência existente (`TaskEvidence`) e, para tentativa sem worktree, "Check the folder": `inspect_project` (ADR 0039) sob demanda, com branch e contagens de `git status` da pasta inteira, dito como tal. Nada é commitado nem integrado.
7. **Encaminhar os eventos que faltavam** (escolha do usuário), fixados no teste de `events.rs`.
8. **Guia:** "Your first task" no Getting started, fora da contagem do tour (a arte do tour é fixa em três passos de setup), feito só quando uma Task está `COMPLETED` (evidência), com ação New task / Open Tasks / Review it.

## Validação

- `cargo test -p cortex-bootstrap --test first_task` (novo, Core real com runtimes falsos): modo automático → `BLOCKED verification.not_configured` → aprovação com o `execution_id` → `COMPLETED` com `HumanApproval`, repetição sem segunda decisão; Agent fixado + modelo → decisão de modelo `task`; modelo não oferecido, Project/Agent desconhecido e Agent de outro projeto recusados sem criar nada; Task presa a Agent parado espera enquanto outro Agent fica livre e roda uma vez quando ele inicia.
- Já cobertos e reexecutados: reinício com Task rodando sem tentativa duplicada (`orchestration.rs::a_restart_requeues_a_running_task_without_duplicating_its_attempt`), cancelamento de Task rodando (`tasks_mcp.rs::cancelling_a_running_task_releases_its_busy_agent`), `kill_recovery.rs`, `verification.rs`.
- `cargo test -p cortex-desktop --bin cortex-desktop` (inclui o encaminhamento de eventos).
- Vitest `firstTask.test.tsx`: escolha de Agent e modelo, esforço ausente, recusa do Core mantém o diálogo, avisos e correções, pedido de permissão ao vivo e Allow, fase/passos só após relato, revisão `BLOCKED`, pasta sob demanda e erro, guia.

## Limitações e atalhos assumidos

- Não há chave de idempotência em `create_objective`: o diálogo cria uma vez enquanto o Core responde (teste existente), mas duas janelas ou um MCP podem criar dois Objectives. Fora de escopo mudar o contrato.
- "Check the folder" mostra a pasta inteira, não o diff da Task; um diff por Task exige registrar a base no início da tentativa ou um worktree (`workspace_isolation`, só Codex).
- Sem verificação configurável pela UI, a primeira Task de um projeto novo sempre pede aprovação humana.
- A pré-checagem usa o último estado conhecido na janela; o Core decide na hora do despacho.

## Handoff às sessões 06/07

- 06 (GitHub): a revisão termina em "Check the folder" e nas decisões approve/retry/cancel; publicar, commitar ou abrir PR é dela. `integrate_task` existe no Core/MCP e não está no desktop.
- 07 (beta): validar em execução real (Claude Code com `permission_prompts`) o pedido de permissão chegando ao vivo depois do encaminhamento de eventos; decidir verificação configurável pela UI e idempotência de criação; teste pré-existente quebrado `agentCardResize.test.tsx` (botão "Resize" removido no restyle 4c4394a).

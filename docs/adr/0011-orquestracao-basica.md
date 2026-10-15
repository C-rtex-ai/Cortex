# ADR 0011 — Orquestração básica: Objective, Task com tentativas, Agent BUSY e dispatcher determinístico

- **Status:** aceito (Sessão 8)
- **Data:** 2026-10-10
- **Contexto:** a S8 (TODO 8.1–8.10; Plan §5.6, §9.3, §9.4, §15, §16.7, §55.2) cria o primeiro Orchestrator: recebe um objetivo, o transforma em Tasks informadas pelo usuário e as entrega a **Agents existentes** até a conclusão, falha ou cancelamento. Ficam de fora: Planner/LLM, Graph Validator formal, Scheduler e fila de admissão, Supervisor (timeouts, stall), routing (S12), spawning, mensagens entre agentes (S9), `BLOCKED`/`WAITING`/`REVIEWING` da Task, Execution como entidade (S19).

## Decisões (confirmadas com o usuário)

1. **Agent `BUSY` + vínculo na Session.** `READY → BUSY → READY` com `current_execution_id` (I-A6), dono único o Agent Manager (`request_busy`, `release_execution`). A Session registra a tentativa vinculada e os turnos em andamento, então input manual e despacho de Task nunca se misturam (o Claude Code enfileira inputs). `send_to_agent` e `interrupt_agent` recusam um Agent `BUSY` (`agent.state_conflict`; cancelar a Task é o caminho). `stop`, crash e shutdown a partir de `BUSY` são suportados.
2. **Objective agregado.** O objetivo do usuário e suas Tasks (1 a 10, dependências por chave local, sem ciclos) são um agregado persistido no registro `objectives` (`schema_version` 1). O status do objetivo é **derivado** das Tasks (não é outra máquina de estados); o resultado são os das Tasks finais. Vira o Task Graph na S19 (`objective_id` ≈ `graph_id`).
3. **1 Task = 1 turno.** O Cortex envia título, descrição, o objetivo e os resultados das dependências diretas a um Agent estruturado cujo runtime declara `turn_completion` (os três adapters declaram). `TurnEnded Completed` → tentativa e Task `COMPLETED` com o texto final como resultado. Retry padrão `max_retries = 1`, backoff 5 s ×2 até 60 s.
4. **Superfícies.** MCP: `create_objective`, `list_tasks`, `get_task_status`, `cancel_task` (Agents só leem). Desktop: o painel Orchestrator vira a entrada de objetivos (1 Task por mensagem) com status e resultado; o item Tasks da sidebar lista Tasks (status, tentativas, motivo de espera, cancelar). Objetivos com várias Tasks e dependências entram pelo MCP.

## Modelo

| Entidade | Estado (dono) | Persistência |
| --- | --- | --- |
| Agent | `CREATED, STARTING, READY, BUSY, STOPPING, STOPPED, FAILED, CRASHED` (Agent Manager) | `agents.json`; `current_execution_id` aditivo (sem mudar `schema_version`) |
| Task | `CREATED → READY → RUNNING → COMPLETED \| FAILED \| CANCELLED`; `RUNNING → READY` no retry/stop (Orchestrator) | dentro do Objective em `objectives.json` |
| Tentativa | `outcome` vazio enquanto roda; `COMPLETED/FAILED/CRASHED/CANCELLED` imutável depois (Orchestrator, até a S19 criar o Execution Manager) | dentro da Task (`attempts[]`) |
| Session | `OPENING/ACTIVE/CLOSING/CLOSED/LOST` + vínculo `execution` e `turns_in_flight` (Agent Manager/SessionRegistry) | volátil |

- **Task** (Plan §15.1): `task_id, objective_id, project_id, title, description, type, status, priority, dependencies, requirements, owner, parent_task_id, assigned_agent_id, retry_policy, result, attempts[], not_before, cause`, timestamps e `correlation_id`. `COMPLETED ⇔ result`; `RUNNING ⇔ tentativa sem outcome` (I-T2, I-T11).
- **Tentativa** (Plan §15.2): `execution_id, attempt_number, agent_id, runtime_id, session_id, process_refs, started_at, finished_at, outcome, cause, failure_class`. O resultado fica em `Task.result` (com o `execution_id` que o produziu), não duplicado na tentativa.
- **Requisitos:** nomes de capability declarada (`interactive_input`, `interrupt`, `streaming`, `turn_completion`); o despacho só usa Agents cujo runtime declara todos, além de `turn_completion`.
- **Fora do modelo nesta sessão:** `timeout` e `isolation` (nascem com o Supervisor e a Isolation Policy, V2: um campo sem quem o aplique seria estado simulado).

## Fluxo

1. `create_objective` valida campos, chaves, dependências e ciclos (`validate_graph`, reaproveitável pelo Graph Validator da S19), o projeto e cada Agent atribuído (existe, mesmo projeto, estruturado, runtime com `turn_completion`). As Tasks sem dependência viram `READY`.
2. **Dispatcher** (thread própria, uma por Core): acorda por evento (`task.ready`, `agent.state_changed`, `session.turn_*`, `session.closed/lost`, `agent.removed`) ou no fim de um backoff; nada de polling. Aplica a regra trivial `plan_dispatch`: Tasks `READY` vencidas, prioridade, depois idade, depois id; Agent atribuído ou o primeiro elegível disponível (ordem de criação); uma Task por Agent; no máximo `orchestrator.max_parallel_tasks` (config, padrão 2) `RUNNING`. Só despacha com o Core `READY`.
3. Despacho: `request_busy` (sob o lock do Agent, `bind_execution` na Session: recusa se há turno em andamento) → `start_attempt` (Task `RUNNING`) → `begin_turn` → confere que a tentativa ainda roda → `send`. Cada passo que perde uma corrida desfaz o anterior; `send` com erro encerra a tentativa `FAILED` (classe pela categoria do erro) e libera o Agent.
4. **Fatos** (`TaskFacts`, assinante do Event Bus, só registra, nunca chama runtime): `session.turn_completed/failed` com `execution_id` → `finish_attempt` e liberação do Agent (`BUSY → READY` quando a Session não tem turno da tentativa); `agent.state_changed` saindo de `BUSY` para `STOPPING` → tentativa `CANCELLED` (Task volta a `READY` sem gastar retry), para `CRASHED/FAILED` → tentativa `CRASHED/FAILED` retryable.
5. **Retry** (Orchestrator, I-T12): falha retryable volta a Task a `READY` com `not_before`; esgotado ou fatal → `FAILED` e dependentes diretos e transitivos `FAILED(task.dependency_failed)` (a S19 os converte em `BLOCKED`). Tentativas canceladas por stop do Agent não contam (decisão humana registrada, I-T6).
6. **Cancelamento:** a tentativa ativa termina `CANCELLED` na hora; o Agent é liberado se nenhum turno dela roda, senão o turno é interrompido (`bound_runtime`, só o da tentativa) e a liberação vem com o fim do turno; interrupt que falha → stop do Agent. Dependentes viram `CANCELLED(task.dependency_cancelled)`. `cancel_objective` cancela o que não terminou.
7. **Shutdown:** `DRAINING` pausa o dispatcher (espera a rodada em curso), `stop_running_agents` leva `BUSY → STOPPING` (tentativas `CANCELLED`, Tasks `READY` para a próxima execução) e a thread termina antes de `STOPPED`.
8. **Boot (TODO 8.9, Plan §31.3):** Agents `BUSY` viram `CRASHED(recovery.cortex_restart)`, o que encerra a tentativa `CRASHED`; `reconcile_after_restart` trata o resto (Task `RUNNING` sem tentativa → `READY`). Nenhuma tentativa ou Process é duplicado; a Task espera um Agent ser iniciado.

## Concorrência

- Ordem de locks inalterada: `AgentManager.mutation → SessionRegistry.state → ProcessSlots`. O Orchestrator tem lock próprio e não chama ninguém sob ele. Nenhum runtime é chamado sob lock; eventos saem pelo Outbox depois do lock.
- O vínculo na Session é o árbitro entre input manual e despacho: o manual registra o turno sob o lock da Session e é recusado com tentativa vinculada; o vínculo é recusado com turno manual em andamento. Todo turno que termina com vínculo pertence à tentativa (`execution_id` no evento).
- A liberação só acontece em Session `ACTIVE`: numa Session que fecha ou se perdeu, quem tira o Agent de `BUSY` é o stop ou o tratamento da saída. Ela é em duas fases sob o lock do Agent: confere que nenhum turno da tentativa roda (`turns_done`), grava `READY` e só então desfaz o vínculo (`unbind`); uma gravação que falha deixa o Agent `BUSY` e ainda vinculado.
- Fato atrasado (turno de tentativa já terminada) não muda a tentativa: só libera o Agent.
- **Reconciliação leve** (Plan §31.3) a cada rodada do dispatcher: tentativa em andamento cujo Agent não a hospeda mais termina como o estado do Agent diz (`STOPPING/STOPPED` → `CANCELLED`; `CRASHED/FAILED` → idem, retryable; `READY` ou removido → `CRASHED(orchestrator.attempt_lost)`). Só acontece quando o fato que a encerrou não pôde ser gravado.
- Rodada com erro de leitura ou gravação → a próxima espera 5 s, mesmo se acordada (sem laço quente). Um pânico na rodada é registrado e o dispatcher segue; `DRAINING` espera a rodada em curso por no máximo 30 s.
- Cancelamento e interrupt são cercados pela tentativa: o interrupt de cancelamento usa a Session só enquanto ela está vinculada à tentativa; o stop de fallback só para o Agent que ainda a hospeda (`request_stop_if`); o `interrupt_agent` manual nunca alcança o turno de uma Task (`unbound_runtime`). Um envio cancelado entre a última conferência e o `send` é interrompido logo depois.
- Entre a reivindicação do Agent e o início da tentativa, um stop ou crash não encontra tentativa: o dispatcher confere de novo se o Agent ainda a hospeda e, se não, encerra a tentativa como o estado do Agent diz.

## Superfícies

- **MCP:** `create_objective` (write), `list_tasks` e `get_task_status` (read), `cancel_task` (control); o DTO do Agent traz `current_execution_id` enquanto `BUSY`. Agents chamadores só leem.
- **Desktop:** commands `list_objectives`, `create_objective`, `cancel_task`, `cancel_objective`; eventos `task.*` encaminhados à janela (sem polling; a UI relê também quando um backoff termina, que não publica evento). O painel Orchestrator cria um objetivo de uma Task por mensagem no projeto do Agent selecionado (ou no único projeto) e mostra o projeto na linha de contexto, porque a Task não é atribuída ao Agent selecionado. A tela Tasks lista Tasks com tentativas, motivo de espera, resultado ou causa, e cancela. `BUSY` desabilita o envio manual; Stop e Restart continuam (cancelam a tentativa, como no Core).

## Validação

- Rust: domínio 140, aplicação 152, infraestrutura 80+31, MCP 67, adapters 113, composition root (agents, architecture, control, lifecycle, mcp, oauth, runtime, `orchestration` 3, `tasks_mcp` 4), desktop 31; Vitest 329. fmt e clippy `-D warnings` limpos.
- E2E na app real com dois Agents Claude Code (haiku) pelo MCP e pela janela: A → B, C (B e C em paralelo em Agents diferentes, B recebe o resultado de A); processo do Agent morto durante a tentativa → tentativa `CRASHED`, Agent `CRASHED`, Task `READY` com backoff, restart do Agent → 2ª tentativa `COMPLETED`; envio manual a Agent `BUSY` recusado; cancelamento com interrupt real (Agent volta a `READY`, dependente `CANCELLED`); objetivo enviado pelo painel concluído e mostrado; regressão V1.0 (enviar, ver saída, parar). Fechamento com `core.stopped`, sem processos filhos, `processes.json` vazio, nenhum segredo no log.
- Revisão adversarial (Core e superfícies): nenhum achado alto; 4 médios e 12 baixos, todos corrigidos com teste quando aplicável (liberação em duas fases, reconciliação, cooldown, cercas de cancel/interrupt, pânico/timeout do dispatcher, rascunho do painel preservado, contexto por projeto, Restart em `BUSY`, título sem caracteres de controle, nome de Agent antes da carga, releitura no fim do backoff, `current_execution_id` no MCP).

## Limitações

- Sem Supervisor: um CLI que trava sem terminar o turno deixa a Task `RUNNING` até o usuário cancelar (S19).
- `process_refs` de runtimes por turno é registrado depois do `send`; um turno que termina antes perde a referência do processo (a Session continua ligando os processos).
- Sem `BLOCKED`: dependentes de uma Task que falhou ficam `FAILED(task.dependency_failed)`.
- Retry repete o turno inteiro; os runtimes não editam arquivos até o Permission System (ADR 0009), então o retry é seguro nesta fase (Plan §45.3.2).
- Um Agent atribuído removido deixa a Task `READY` com motivo `waiting.assigned_agent_missing` até o usuário cancelar.
- `poll_agent_events` (MCP) não traz o `execution_id` das transições de/para `BUSY`; o vínculo aparece em `get_agent_status` (`current_execution_id`) e nas tentativas das Tasks.
- Um projeto criado fora da janela (por exemplo, por outro cliente do host) só aparece na linha de contexto do painel depois de recarregar a janela: não há evento `project.*`.

# ADR 0023 — Scheduler do grafo de Tasks

- **Status:** aceito e implementado (sessão 07 da sprint `Planning/sprint-orquestracao/`, decisões do usuário de 2026-10-23).
- **Data:** 2026-10-23
- **Contexto:** até aqui o despacho era a regra trivial do ADR 0011 (`plan_dispatch`): Tasks `READY` vencidas, ordenadas por prioridade estrita, depois `created_at`, depois id. Faltavam quatro coisas:
  - **Fome.** Uma Task `low` podia esperar para sempre enquanto chegassem Tasks `high`.
  - **Duas fontes do motivo de espera.** O dispatcher e as views calculavam por caminhos separados (`plan_dispatch` e `wait_reason`). A tela dizia "vai rodar" (sem motivo) para uma Task que perdia o Agent ou a vaga para outra de prioridade maior.
  - **Dependências não conferidas no início.** `start_attempt` olhava só o estado `READY` da Task.
  - **Dependente de uma Task `BLOCKED`.** Mostrava só "esperando 1 dependência", sem dizer que a dependência espera uma pessoa.
  - **Fora deste ADR:** reservas e limites de despacho concorrente além de `max_parallel_tasks` (sessão 08), fairness por Objective, eventos de mudança do motivo de espera.

## Decisões

### 1. Decisão tipada

`crates/cortex-domain/src/scheduler.rs` expõe `schedule(objectives, candidates, max_parallel, now, policy, correlation_id) -> Vec<TaskDecision>`. Cada `TaskDecision` tem `task_id`, `decision` e o `correlation_id` da rodada (a do dispatcher ou a da leitura). A função é pura: não faz I/O, não toma lock, não lê relógio próprio e não usa aleatoriedade.

| Categoria do prompt | `Decision` | Detalhe (`WaitReason`, código) |
| --- | --- | --- |
| elegível | `Dispatch(Assignment)` | a decisão do Router (`route`) vai junto |
| aguardando dependência | `Wait` | `Dependencies` (`waiting.dependencies`), `DependencyBlocked` (`waiting.dependency_blocked`, novo) |
| sem agente capaz | `Wait` | `NoEligibleAgent`, `AssignedAgentIneligible`, `AssignedAgentMissing`, `NotRoutable` |
| sem agente livre | `Wait` | `NoAvailableAgent`, `AgentUnavailable` |
| limite atingido | `Wait` | `ParallelLimit` (`waiting.parallel_limit`) |
| bloqueada | `Wait` | `Blocked` (`waiting.blocked`) |
| falha terminal | `Ended { cause }` | `FAILED` ou `CANCELLED`, com a causa da Task |
| (demais) | `Wait(Backoff)`, `Running`, `Completed` | |

`Candidate`, `Assignment` e `WaitReason` saíram de `orchestrator.rs` para o novo módulo, sem mudar de forma; `routing.rs` passou a importá-los de lá. `plan_dispatch` e `wait_reason` foram removidos: uma fonte só.

### 2. Elegibilidade e dependências verificadas

Uma Task vai ao Router só quando cumpre três condições:

- está `READY`;
- passou do backoff;
- toda dependência está `COMPLETED`.

`COMPLETED` exige evidência desde o ADR 0020: verificação aprovada ou aprovação humana. Um turno que terminou, ou uma verificação em andamento, não libera dependentes.

- O scheduler confere as dependências mesmo de uma Task `READY` (`dependencies_completed`). Não confia só no estado gravado.
- `Orchestrator::start_attempt` faz a mesma conferência sob o seu lock e devolve `Ok(None)` (nada muda) para uma Task com dependência incompleta. O dispatcher então libera o Agent, como em qualquer corrida perdida.
- Conclusões antigas sem evidência (schema < 2) continuam contando como `COMPLETED`: eram conclusões pela regra da época, e exigir evidência deixaria seus dependentes presos para sempre.
- A validação do grafo (chaves, ciclos) continua só na criação do Objective (`validate_graph`). O scheduler apenas lê o grafo.

### 3. Ordem determinística com crédito de prioridade (decisão do usuário)

Chave de uma Task vencida: `(pronta_desde − nível × 5 min, created_at, task_id)`, em ordem crescente.

- **`nível`.** `low` = 0, `normal` = 1, `high` = 2. O crédito é `PRIORITY_CREDIT_MILLIS = 300 000`, constante documentada aqui e não configurável.
- **`pronta_desde`.** É `max(updated_at, not_before)`. Uma Task `READY` só muda saindo de `READY`, então seu `updated_at` é quando ela ficou pronta. Depois de uma falha, ela fica pronta quando o backoff termina e entra na fila a partir daí.
- **Efeito.** Uma `high` passa à frente de uma `normal` que espera há menos de 5 min e de uma `low` que espera há menos de 10 min. Depois disso a mais antiga vai primeiro. Nenhuma sequência de Tasks de prioridade maior deixa uma antiga sem vez.
- **Estável.** A chave lê só instantes gravados. A posição de uma Task que espera não muda com o passar do tempo, e `now` só decide o backoff. O empate fica com `created_at` e depois com o id.
- **Despacho.** Cada Task vencida, na ordem, recebe o Agent que o Router escolher entre os que nenhuma anterior pegou na rodada. Uma Task para a qual o Router não acha Agent espera, mas não segura as seguintes. Quando `max_parallel_tasks` Tasks já rodam ou vão rodar nesta rodada, as demais roteáveis esperam com `ParallelLimit`.

### 4. Integração na Application

- **Dispatcher (`Orchestration::round`).** Lê Objectives e Agents, monta os `Candidate`, chama `schedule` com o `correlation_id` da rodada e despacha os `Dispatch` na ordem. O despacho continua como no ADR 0011: `request_busy`, `start_attempt`, `begin_turn`, conferência, `send`. Nenhum lock do Core fica preso durante a chamada ao runtime.
- **Views (`list_objectives`, `get_task`, `create_objective`, decisões sobre Tasks).** `dispatch_facts` chama `schedule` uma vez por leitura, sobre todos os Objectives, e `TaskView.waiting` é o `Wait` dessa decisão. O motivo mostrado pela UI e pelo MCP é o mesmo que o dispatcher usaria naquele instante.
  - Mudou: uma Task que perde o Agent ou a vaga para outra de prioridade maior agora mostra `waiting.no_available_agent` ou `waiting.parallel_limit`, e não mais nada.
  - Superfícies sem mudança de formato: o desktop e a tool MCP já repassam `{code, message}`. O código novo está em `docs/reference.md` e `docs/user-guide.md`.

### 5. Propagação

Sem mudança (ADR 0011, ADR 0020). `FAILED` leva os dependentes a `FAILED(task.dependency_failed)`, e `CANCELLED` a `CANCELLED(task.dependency_cancelled)`, nas mesmas transições do Orchestrator. A decisão deles é `Ended`.

`BLOCKED` não propaga. Os dependentes ficam `CREATED` com `waiting.dependency_blocked`, cuja mensagem nomeia a Task bloqueada. Uma aprovação conclui a Task e promove os dependentes.

### 6. Eventos duplicados e repetição

`schedule` é pura: o mesmo estado e os mesmos Agents dão as mesmas decisões, e a ordem de leitura dos Objectives não muda nada. Os fatos repetidos já eram idempotentes:

- um fim de tentativa já encerrada é fato atrasado;
- `start_attempt` recusa uma Task que não está vencida;
- a liberação do Agent confere o `execution_id`;
- os wake-ups se fundem no `Signal`.

Testes cobrem a repetição de `task.ready`, `agent.state_changed` e `session.turn_completed` com o Core real.

Decisões de espera não viram eventos. Elas são recalculadas a cada leitura, e a tela Tasks relê em `task.*` e `agent.state_changed`. O despacho já publica `routing.decision` e `task.started` com o `correlation_id` da rodada.

## Alternativas descartadas

- **Promoção por degrau** (a cada 5 min sobe um nível, usando `now`): mesmo efeito, mas a ordem entre duas Tasks muda com o tempo e depende do relógio da rodada.
- **Crédito em `config.toml`:** sem pedido de ajuste; tocaria infraestrutura, bootstrap e docs. Fica a constante.
- **Manter `plan_dispatch` e `wait_reason` lado a lado:** duas regras que precisariam concordar, e não concordavam sobre a Task que perde o Agent ou a vaga na rodada.
- **Exigir evidência das conclusões antigas:** prenderia dependentes sem que nenhuma ação os soltasse (`COMPLETED` é terminal).

## Limites e riscos

- **Sem fairness por Objective.** Um Objective com muitas Tasks prontas no mesmo instante vai inteiro antes de outro, de mesma prioridade, que ficou pronto depois (FIFO pela chave).
- **`updated_at` como "pronta desde".** Uma operação futura que altere uma Task `READY` sem tirá-la de `READY` (por exemplo, o reassign da sessão 15) precisa decidir se ela volta ao fim da fila.
- **Rodada com todas as Tasks vencidas.** O Router é consultado para todas, mesmo depois do limite, para dar o motivo. Com no máximo 10 Tasks por Objective isso é barato; não há cache.
- **`Dependencies { pending: 0 }`.** Aparece só para uma Task `CREATED` com tudo concluído, estado que o Orchestrator nunca grava (ele promove na mesma escrita).

## Evidência

| Bloco | Teste | Onde |
| --- | --- | --- |
| 1, 3 | `the_dispatch_rule_orders_by_priority_then_age_and_respects_the_parallel_limit`, `an_old_task_passes_newer_higher_ones_once_its_credit_is_spent`, `a_retried_task_queues_from_the_end_of_its_backoff`, `ties_break_by_creation_then_id_and_the_same_facts_give_the_same_decisions` | `crates/cortex-domain/src/scheduler/tests.rs` |
| 1 | `an_assigned_task_waits_for_its_agent_and_the_reason_says_why`, `only_structured_agents_of_the_project_with_turn_completion_and_the_requirements_are_eligible`, `the_preferred_runtime_goes_first_and_never_excludes_another_candidate`, `a_task_pinned_to_an_agent_that_cannot_run_it_never_holds_up_the_others` | idem |
| 2, 5 | `a_fan_out_runs_in_parallel_and_the_fan_in_waits_for_every_branch`, `a_failed_or_cancelled_dependency_ends_its_dependents_and_a_blocked_one_holds_them`, `a_ready_task_whose_dependency_has_not_completed_never_starts` | idem |
| 6 | `a_repeated_fact_changes_no_decision` | idem |
| 4 | `the_dispatcher_starts_the_task_the_scheduler_ranks_first_so_an_old_one_does_not_starve`, `repeated_facts_and_wake_ups_start_nothing_twice`, `a_dependent_of_a_blocked_task_says_so_and_runs_only_once_a_person_approves` | `crates/cortex-application/src/orchestration/tests.rs` |

- **Mutação.** Com o crédito tornado infinito (prioridade estrita, a regra anterior), `an_old_task_passes_newer_higher_ones_once_its_credit_is_spent` e o teste do dispatcher falham.
- **Resultados (2026-10-23).**
  - Testes por crate: domínio 295, aplicação 251, infraestrutura 146 + 2 + 32, MCP 69, adapters 48/55/73.
  - Bootstrap: `architecture` 4, `orchestration` 4, `tasks_mcp` 6, `verification` 8, `kill_recovery` 21, `hooks` 2 (+1 real ignorado).
  - Os três testes novos da aplicação repetidos 5 vezes, sem falha.
  - `cargo check --workspace --all-targets` e `cargo clippy --workspace --all-targets -- -D warnings` limpos. `rustfmt --check` limpo nos arquivos tocados.
  - `cargo fmt --all --check` falha só em arquivos que esta sessão não tocou: `runtimes.rs`, `setup.rs`, `domain/verification.rs` e os testes de Codex e OpenCode.
  - Não rodados: os testes de bootstrap fora do escopo (`codex`, `opencode`, `runtime`, `control` e os demais); Vitest, porque a UI não mudou.
- **Sem execução real de modelo.** Nenhuma das execuções de D-09 foi usada.

## Handoff

Próxima sessão (08): limitar o despacho concorrente com reservas de recursos. O ponto de entrada é o laço de `Orchestration::round` sobre os `Decision::Dispatch`. O limite atual é só `max_parallel_tasks`, contado em `schedule`.

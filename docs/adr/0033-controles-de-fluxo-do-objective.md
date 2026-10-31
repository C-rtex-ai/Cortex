# ADR 0033 — Controles de fluxo do Objective: pausa, retomada, cancelamento com prazo e reatribuição

- **Status:** aceito e implementado (sessão S15 da sprint `Planning/sprint-orquestracao/`, 2026-10-29; issue Linear WIT-16).
- **Data:** 2026-10-29
- **Contexto:** o operador só podia cancelar. Cancelar encerra o Objective inteiro e não volta; não havia como segurar uma coordenação por um tempo, retomar só o que ainda podia andar, nem tirar uma Task de um Agent que parou. O cancelamento também confiava no runtime: a Execution acabava no ato, mas o Agent seguia `BUSY` com o turno enquanto o runtime quisesse, sem prazo. A S15 pede pausa que impede novos claims, cancelamento propagado com prazo e um token que ordene as decisões, retomada que relê o grafo, reatribuição segura, estados agregados que nunca declarem sucesso sem evidência, e convergência em toda falha intermediária.
  - Fora deste ADR: MCP, comandos Tauri e tela (S16, como diz o handoff), pausa por Task, tela de revisão e edição do DAG de uma proposta (ADR 0031), tempo de prazo configurável.
  - O usuário decidiu nesta sessão (AskUserQuestion, todas as opções recomendadas aceitas): a pausa é o fluxo do Objective e não um estado de Task; `drain` por padrão e `interrupt` opcional; cancel com commit imediato, prazo de 30 s e geração; só Core, API de aplicação e eventos, sem Workflow, em branch nova com commit.

## Decisões

### 1. A pausa é o fluxo do Objective, não estado de Task (`cortex-domain/src/flow.rs`)

- `Flow` mora dentro do `Objective`: `generation`, `state` (`RUNNING ⇄ PAUSED`, com tabela de transição própria como `TaskState`), `policy`, a nota da pessoa, quem decidiu e quando. Cada Task segue no estado do seu ciclo de vida: uma Task `READY` de um Objective pausado continua `READY`, uma `RUNNING` continua `RUNNING`. Pausar não é cancelar (nenhuma Task acaba) nem `READY` (nada é movido para fingir espera).
- O `Orchestrator` aplica a decisão sob o mesmo `mutation` que move Tasks e grava tudo em uma escrita. Dois pontos barram o início, e os dois são o mesmo fato visto de lados diferentes:
  - `scheduler::standing` devolve `WaitReason::Paused` (`waiting.objective_paused`) para toda Task `CREATED`/`READY`. A pausa vem antes de dependência, backoff e limites, porque é o motivo que uma pessoa pode mudar. `BLOCKED` continua dizendo `waiting.blocked`: a decisão que ela espera segue sendo de uma pessoa, e continua possível durante a pausa.
  - `Orchestrator::start_attempt` devolve `Ok(None)` para um Objective pausado. É o ponto único onde o início é decidido (ADR 0024), então um round que decidiu antes da pausa a encontra aqui; o `claim` devolve o Agent que tomou e não deixa Execution nem sessão presa.
- O registro não muda de schema. `flow` só é escrito se não for o padrão (`Flow::is_default`), então `objectives.json` continua `schema_version 3` e um Objective que ninguém controlou grava o mesmo registro de antes.

### 2. O que a pausa faz com as execuções ativas

- `PausePolicy::Drain` (padrão): as tentativas ativas terminam sozinhas; o que elas liberam espera.
- `PausePolicy::Interrupt`: cada Execution cujo turno roda termina `CANCELLED` com a causa `objective.paused`, reaproveitando a aresta `RUNNING → READY` que o ciclo da Task já tem para a tentativa interrompida (ADR 0011): não gasta retry e não cria backoff. O Application interrompe o turno com o mesmo caminho do cancelamento (`end_cancelled_attempt`). Uma verificação em andamento não é turno, não é interrompida e termina com o próprio veredicto (ADR 0020); nada inicia a partir dele.
- Pausar de novo é repetição e não muda nada, exceto `Interrupt` sobre uma pausa `Drain`, que a aperta uma vez e interrompe o que ainda roda. Um `Drain` nunca afrouxa um `Interrupt`.
- Pausar um Objective cujas Tasks todas acabaram é `objective.state_conflict`.

### 3. Cancelar: commit imediato, prazo de 30 s e token de geração

- `cancel_objective` continua atômico como era: as Tasks abertas e suas Executions terminam `CANCELLED` na mesma escrita, e o Application interrompe os turnos. Mudou o que vem depois: a decisão ganha uma geração, e há um prazo.
- **Geração.** `Flow.generation` só cresce, de um por decisão efetiva (pausa, retomada, cancelamento). É persistida, vai em todo evento `objective.*` e na visão. Um consumidor que tem um snapshot descarta o evento com geração menor ou igual; ao reconectar, snapshot e eventos não duplicam nem regridem. Uma repetição não é decisão e não incrementa. O que fecha um passo de propagação contra uma tentativa mais nova continua sendo o `ExecutionId` (ADR 0028), que é único por tentativa: o passo só age se o Agent ainda hospeda aquela Execution.
- **Prazo.** `SHUTDOWN_GRACE_SECS = 30` (`flow.rs`, constante documentada, sem configuração). O Supervisor (ADR 0028), no mesmo round que já cuidava do deadline e do heartbeat, para o Agent que ainda hospeda uma Execution terminal cuja causa é `task.cancelled` ou `objective.paused` quando `finished_at + 30 s` passou. O round dorme até esse instante e acorda em `task.cancelled`, `objective.paused` e `objective.cancelled`. Parar o Agent encerra a árvore de processos e devolve o slot.
- Não há registro de propagação pendente. O que falta fazer é derivado de dois fatos já gravados (a Execution terminal com a causa, e o Agent `BUSY` com ela), então um passo que não rodou (queda, pânico, interrupt aceito e ignorado) é terminado pelo próximo round do Supervisor, sem reinício. Se houve reinício, o recovery faz o resto (decisão 7).

### 4. Retomar: o grafo é relido, quem roda é decidido no próximo round

- `resume_objective` volta o fluxo a `RUNNING`, incrementa a geração e relê o grafo (`promote_ready`: toda Task `CREATED` com as dependências `COMPLETED` fica `READY`). Não lembra nada de antes da pausa: capacidades, saúde dos runtimes, limites, leases e backoff são decididos pelo `schedule()` do round seguinte, a partir do estado desse momento. Um backoff que corria continua de onde estava (`not_before` não é zerado), e uma tentativa interrompida segue como a próxima tentativa, sem retry gasto.
- A visão devolvida pela aplicação é a mesma de `list_objectives`: para cada Task, se é elegível agora ou por que espera, com o motivo estável.
- O evento `objective.resumed` acorda o dispatcher. Retomar um Objective que roda é repetição.

### 5. Reatribuir (`Orchestrator::reassign_task`, `CortexApi::reassign_task`)

- Move uma Task que espera para outro Agent do projeto, ou para nenhum (qualquer Agent elegível). Só `CREATED`, `READY` ou `BLOCKED`, sem Execution rodando. O estado da Task não muda (uma `BLOCKED` continua sendo decidida com `retry_task`) e `updated_at` também não: mover não é tornar pronta, e o lugar dela na fila não muda.
- Registra `Reassignment { from, to, execution_id, reason, decided_by, decided_at }` na Task, em ordem, e publica `task.reassigned` com os Agents e a tentativa; a nota da pessoa fica no registro, não no evento.
- `seen` (a tentativa que a pessoa viu) funciona como em `approve_task`: se a última tentativa já é outra, `task.state_conflict`. Pedir de novo o mesmo movimento, para a mesma tentativa ou para o Agent que a Task já tem, não muda nada, mesmo se a Task já rodou de novo.
- O Application recusa enquanto o recurso não foi solto: a última tentativa terminou, mas o Agent dela ainda a hospeda (um turno cancelado que ainda acaba), ou a árvore da verificação ainda roda. Exige também que o destino possa rodar Tasks do projeto (`ensure_can_run_tasks`). Outro Agent começaria na mesma pasta, ou no mesmo worktree, que o primeiro ainda mexe. O worktree é da Task e é reaproveitado pela tentativa seguinte (ADR 0027), então o que o Agent novo herda é o que a tentativa anterior deixou.
- Uma sessão antiga não afeta a nova: a Execution nova nasce em outra sessão, e um fato tardio da antiga encontra a Execution já terminada e não muda nada.

### 6. Estado agregado do Objective (`ObjectiveStatus`, `Objective::status`)

Derivado das Tasks e do fluxo, nesta ordem: com alguma Task aberta, `PAUSED` se a pessoa pausou, senão `BLOCKED` se há uma `BLOCKED` e nada pode andar, senão `RUNNING`; com todas terminadas, `FAILED` se alguma falhou, senão `CANCELLED` se alguma foi cancelada, senão `COMPLETED`. Logo `COMPLETED` exige todas as Tasks `COMPLETED`, e uma Task só entra em `COMPLETED` com evidência (verificação que passou, ou aprovação humana, ADR 0020). O teste varre as 7³ combinações de estados, pausadas ou não, e confere essa implicação; outro percorre os dois caminhos reais de conclusão e confere a evidência de cada Task.

### 7. Recuperação no boot

- `flow` é lido com o Objective. `reconcile_after_restart` (TODO 8.9) não muda: a Execution `RUNNING` termina `CRASHED` com `recovery.cortex_restart` e a política de retry decide. Em um Objective pausado a Task volta `READY` e fica barrada; a pausa sobrevive ao reinício, e a retomada a deixa correr.
- Convergência em falha intermediária: a decisão e as Executions são uma escrita atômica, então não existe meia-decisão. O que fica fora dela é só o runtime, e nenhum runtime sobrevive a um reinício (o recovery encerra os processos do `processes.json` e põe os Agents ativos em `CRASHED`); sem reinício, o Supervisor para o Agent depois do prazo. Nenhuma Execution, reserva (o slot de processo vai com o processo; a lease de `paths` e o limite vão com a Execution) nem processo fica órfão.

### 8. Permissões, eventos e API

- Ações `pause_objective`, `resume_objective` e `reassign_task`, todas da classe Control: só uma pessoa; Agents e hooks são negados (I17).
- Eventos: `objective.paused` (com `policy` e as Executions interrompidas), `objective.resumed`, `objective.cancelled` (com as interrompidas) e `task.reassigned`. Todo `objective.*` carrega `objective_id`, `generation`, `reason` (um texto estável) e `decided_by`. Quando há tarefas movidas, o evento da decisão sai primeiro e os `task.*` vêm em seguida, na ordem em que foram gravados.
- Aplicação: `pause_objective`, `resume_objective` e `reassign_task` (cada um com a variante `_as(context)`), no mesmo desenho dos demais casos de uso de controle. O Supervisor passou a acordar com os eventos de decisão.
- `ObjectiveStatus::Paused` chega à UI como a string `PAUSED`; o tipo, a cor do ponto e a permanência do botão Cancel num Objective pausado são as únicas mudanças da tela.

## Alternativas descartadas

- **`TaskState::PAUSED`.** Permitiria pausar uma Task sozinha, mas mexe em todos os `match` do domínio, nos DTOs, na UI, no MCP e nos testes, e cria a pergunta de qual estado cada Task retoma. A S15 pede pausar a coordenação inteira.
- **Cancelamento em duas fases** (a Execution fica `RUNNING` até o runtime confirmar a parada). Fecharia a janela da lease de `paths`, mas reescreve o cancelamento atual, a regra de que cancelar vence a conclusão e a maior parte dos seus testes; o prazo de 30 s com o Supervisor dá a mesma convergência com o desenho existente.
- **Registro persistido de propagação pendente.** Seria uma segunda fonte de verdade para algo que dois fatos já gravados dizem.
- **`expected_generation` nas ações.** Daria concorrência otimista às telas, mas é uma decisão de superfície; a S16 o acrescenta se a UI precisar.
- **Reatribuir também reabrir** (um `retry` junto). Mistura duas decisões e apaga a regra de que uma `BLOCKED` só sai por ação humana explícita.
- **Exigir evidência dentro de `Objective::status()`.** O ADR 0020 deixou as Tasks `COMPLETED` anteriores à verificação como estão, marcadas sem evidência; recusar o sucesso a elas mudaria o que o operador vê dos Objectives antigos sem poder fazer nada a respeito.
- **Pausar cancelando as Executions e movendo as Tasks para `READY` em todos os casos.** Perderia o trabalho em andamento na política `drain` e confundiria pausa com fila.

## Limites e riscos

- **Lease de `paths` livre no commit do cancelamento.** Um runtime lento pode escrever na pasta por até 30 s depois de a Task estar `CANCELLED`, e outra Task com `paths` que se sobrepõem pode começar nessa janela. Tasks isoladas em worktree não têm o problema.
- **A pausa é por Objective.** Não há pausa de uma Task só. Reatribuir e cancelar já são por Task.
- **`interrupt` não alcança uma verificação** em andamento (ela termina com o próprio timeout, ADR 0020) nem um runtime que não declara `interrupt` (nesse caso o Agent é parado, como no cancelamento).
- **Um reinício no meio de um `drain` gasta um retry** da Task que rodava, como qualquer reinício (TODO 8.9): é o comportamento do recovery, não da pausa.
- **O prazo é uma constante.** Não há ajuste por runtime nem por Task.
- **Sem execução real.** Nenhum teste chamou um modelo (D-09); o fluxo foi exercitado com o runtime fake, o relógio fake e, no boot, o Core real com armazenamento em arquivo.
- **Sem MCP, Tauri nem tela de controle.** A S16 expõe pausa, retomada e reatribuição, e as torna operáveis e inspecionáveis.

## Evidência

| Regra | Teste | Onde |
| --- | --- | --- |
| Transições do fluxo, repetição, escalada, geração, registro sem fluxo lido como `RUNNING` | `the_flow_accepts_exactly_running_to_paused_and_back`, `pausing_and_resuming_are_idempotent_and_count_each_real_decision`, `interrupting_tightens_a_drain_pause_once_and_a_drain_never_loosens_it`, `a_cancellation_ends_a_pause_and_still_counts_as_a_decision`, `the_default_flow_is_not_written_and_a_record_without_one_reads_as_running` | `crates/cortex-domain/src/flow.rs` |
| Pausa barra todo início e as Tasks guardam o estado | `a_paused_objective_starts_nothing_and_every_task_keeps_its_own_state`, `a_paused_objective_dispatches_nothing_and_says_why_while_another_one_goes_on` | `orchestrator.rs`; `scheduler/tests.rs` |
| `interrupt`: sem retry, sem backoff, só turnos, tentativa seguinte numerada | `pausing_twice_is_one_decision_and_interrupting_tightens_a_drain_pause_once`, `an_interrupted_task_runs_again_after_the_resume_as_the_next_attempt`, `a_pause_that_interrupts_leaves_a_verification_to_end_by_itself` | `orchestrator.rs` |
| O que acabou durante a pausa continua acabado; nada a reabrir | `what_ended_while_the_objective_was_paused_stays_ended_after_the_resume`, `nothing_left_cannot_be_paused_and_resuming_one_that_runs_is_a_repeat` | `orchestrator.rs` |
| Cancelar é uma geração, termina a pausa e é idempotente | `cancelling_an_objective_is_one_more_generation_that_ends_the_pause_and_names_what_it_interrupted` | `orchestrator.rs` |
| Reatribuir: de/para/motivo, só quem espera, `seen`, repetição, `BLOCKED` | `a_waiting_task_moves_recording_from_to_and_why_and_a_repeat_changes_nothing`, `only_a_task_that_waits_can_move_and_the_move_names_the_attempt_the_person_saw`, `a_blocked_task_moves_and_stays_blocked_and_an_ended_one_cannot_move` | `orchestrator.rs` |
| Estado agregado e evidência | `the_status_of_an_objective_follows_its_tasks_and_its_pause_in_a_fixed_order` (7³ × pausa), `an_objective_completes_only_when_every_task_has_evidence_however_it_completed` | `orchestrator.rs` |
| Pausa durante o claim | `a_pause_between_the_decision_and_the_claim_reserves_nothing_and_the_resume_decides_again` | `crates/cortex-application/src/orchestration/tests.rs` |
| `drain` e `interrupt` pelo Core inteiro, e os eventos reconstroem o estado | `a_pause_that_drains_lets_the_running_attempt_end_and_starts_nothing_until_the_resume`, `a_pause_that_interrupts_ends_the_turn_frees_the_agent_and_the_resume_runs_the_task_again` | `crates/cortex-application/src/flow/tests.rs` |
| Cancel com runtime lento, prazo, e propagação que não rodou | `a_cancellation_a_runtime_is_too_slow_to_obey_keeps_the_agent_until_the_grace_and_then_stops_it`, `a_slow_turn_that_ends_within_the_grace_is_released_and_never_stopped`, `a_cancellation_whose_propagation_never_ran_is_finished_by_the_supervisor_after_the_grace` | `flow/tests.rs` |
| Retomar depois de retry, com backoff e contagem | `resuming_after_a_retry_keeps_the_backoff_and_counts_the_next_attempt` | `flow/tests.rs` |
| Reatribuir em sessão antiga e com o recurso ainda preso | `reassigning_after_the_old_agent_session_ended_moves_the_task_and_the_old_attempt_changes_nothing`, `a_task_cannot_move_while_the_attempt_that_was_cancelled_still_ends_on_its_agent` | `flow/tests.rs` |
| Só uma pessoa decide; nota validada | `only_a_person_pauses_resumes_or_reassigns_and_a_note_is_checked`, `actions_are_named_after_their_use_cases_and_classified` | `flow/tests.rs`; `permission.rs` |
| Persistência | `a_pause_and_a_reassignment_survive_a_reload_and_an_objective_nobody_controlled_writes_neither` | `crates/cortex-infrastructure/src/repositories.rs` |
| Reconstrução no boot com o Core real | `a_pause_and_a_move_survive_a_crash_and_nothing_starts_until_the_resume` | `crates/cortex-bootstrap/tests/orchestration.rs` |

Execuções, contagens e mutações: `Planning/baseline.md`, "Execução da sessão 15 da sprint".

# ADR 0022 — Execution como entidade própria

- **Status:** aceito e implementado (sessão 06 da sprint `Planning/sprint-orquestracao/`, decisões do usuário de 2026-10-22).
- **Data:** 2026-10-22
- **Contexto:** até aqui cada tentativa de uma Task era um registro `attempts[]` dentro da Task (ADR 0011, ADR 0020). O estado da tentativa era lido do array e mudado por métodos da Task. O Plan (I1, I4, I5) trata Execution como entidade distinta de Task. O scheduler de DAG (sessão 07) precisa consultar tentativas por id e estado sem varrer Tasks.
  - Fora deste ADR: Execution Manager, `resume` com `resumed_from_execution_id`, estados `WAITING`/`REVIEWING`, campos novos nas superfícies.
  - Divergência do prompt: ele fala em migração v1→v2. `objectives.json` já estava no schema 2 desde o ADR 0020, então a migração nova é v2→v3, e um arquivo v1 vai direto a v3.

## Decisões

### 1. Entidade

`Execution` (`crates/cortex-domain/src/execution.rs`) tem id, `task_id`, `objective_id`, `attempt_number`, `parent_execution_id` (a tentativa anterior da mesma Task; `null` na primeira), Agent, runtime, Session, processos, `state`, `started_at`/`finished_at`, `cause`, `failure_class`, `result` (o texto do turno, só em `COMPLETED`), `routing` e `verification`.

### 2. Estados

`ExecutionState`: `RUNNING → COMPLETED | FAILED | CRASHED | CANCELLED` (decisão do usuário). São os desfechos que a tentativa já tinha. A fase de verificação (ADR 0020) continua visível no status do registro de verificação, sem um estado `VERIFYING` que o duplicaria. `transition_to` recusa qualquer outra transição com `state.invalid_transition`, máquina `execution_lifecycle`.

### 3. Dono único das transições

- As transições são métodos `pub(crate)` da `Execution`: `start`, `add_process`, `set_verification`, `open_verification_mut` e `finish`. Só o `Orchestrator` as chama, pelo `Objective`.
- Uma Execution terminal não muda mais: `finish` falha, `add_process` e `set_verification` devolvem `false`, e a verificação deixa de ser mutável.
- `Objective::start_execution` numera a tentativa, liga o `parent_execution_id` à anterior e recusa `execution.already_running` enquanto outra Execution da mesma Task roda (I5).
- `Orchestrator::start_attempt` recusa `execution.duplicate_id` para um id já usado em qualquer Objective. Um retry é sempre uma Execution nova.
- A semântica de retry e de verificação não mudou: as mesmas funções (`next_after`, `retry_decision`, `end_attempt`) recebem o número de falhas do `Objective` em vez de lê-lo da Task.

### 4. Onde vive

Decisão do usuário: no próprio `objectives.json`, em `executions[]` do Objective, ao lado de `tasks[]`. A Task perde `attempts[]` e não guarda cópia nem lista de ids: a Execution aponta para a Task. Cada transição continua sendo uma única escrita atômica do agregado.

Consultas: `Objective::executions`, `execution`, `executions_of`, `running_execution`, `last_execution` e `failures`.

### 5. Fachada

`TaskView` ganhou `executions` (as da Task, em ordem de tentativa). O DTO do desktop e a tool MCP continuam publicando `attempts[]` com os mesmos campos, montado a partir delas. UI e clientes MCP não mudam.

### 6. Migração (schema 3)

`migrate_objectives` (`crates/cortex-infrastructure/src/repositories.rs`) roda no boot, antes do recovery, sobre o JSON do registro.

- **v1 ou v2 → v3.** Os `attempts` de cada Task saem dela e viram `executions` do Objective, na ordem das Tasks e das tentativas. Cada uma ganha `task_id`, `objective_id`, `parent_execution_id` e `state` no lugar de `outcome` (`RUNNING` quando não há). Uma `COMPLETED` que o resultado da Task nomeia ganha esse resultado.
- **Nada se perde.** Todo outro campo, conhecido ou não, fica como estava.
- **Erro seguro.** O resultado precisa ler como Objectives v3, com no máximo uma Execution rodando por Task, antes de qualquer escrita. Se não ler, o arquivo fica intocado, nenhuma cópia é criada e o boot falha com `storage.corrupt_record`.
- **Backup e escrita.** Em seguida o arquivo é copiado byte a byte para `objectives.v1.json.bak` ou `objectives.v2.json.bak` (uma cópia que já exista é mantida) e regravado atomicamente.
- **Idempotente.** O log `storage.objectives_migrated` passa a ter `from_schema_version`.

## Alternativas descartadas

- **`executions.json` próprio:** duas escritas por transição, sem atomicidade entre Task e Execution, e reconciliação no boot.
- **Estado `VERIFYING`:** duplicaria o status do registro de verificação.
- **Lista `execution_ids` na Task:** dupla fonte de verdade para a mesma relação.
- **Alias `Attempt = Execution`:** esconderia a mudança. As superfícies passaram a usar `Execution`, e o nome `attempts` ficou só no formato de fio.

## Limites e riscos

- **Campos desconhecidos.** A migração preserva campos desconhecidos, e o backup guarda o arquivo original. A gravação tipada seguinte, como já acontecia desde o ADR 0011, mantém só os campos conhecidos.
- **Validação só na migração.** A regra de uma Execution rodando por Task é garantida em toda transição e conferida na migração. Um `objectives.json` v3 editado à mão não é revalidado na leitura.
- **Downgrade.** Um Cortex anterior recusa o arquivo v3 (`storage.unsupported_schema_version`). Para voltar, restaure o backup.
- **Plan desatualizado.** `Planning/Plan.md` ainda diz que Execution "ainda não é entidade própria". Não foi editado nesta sessão.

## Evidência

| Bloco | Teste | Onde |
| --- | --- | --- |
| 1–2 | `only_running_moves_and_only_to_an_end`, `a_started_execution_runs_and_names_its_task_objective_and_parent`, `a_terminal_execution_never_changes_again`, `the_end_records_the_result_only_of_a_completed_execution`, `a_process_and_a_verification_are_recorded_once_while_it_runs`, `an_open_verification_ends_as_what_ended_the_execution_says`, `an_execution_round_trips_through_json_with_its_state_as_text` | `crates/cortex-domain/src/execution.rs` |
| 3–4 | `each_attempt_is_a_new_execution_after_the_last_and_only_one_runs`, `an_objective_round_trips_through_json_with_every_field`, `a_finished_attempt_counts_as_a_failure_only_when_it_failed_or_crashed` | `crates/cortex-domain/src/task.rs` |
| 3 | `a_retryable_failure_is_retried_after_the_backoff_with_a_new_attempt` (id novo, `parent_execution_id`), `a_start_that_reuses_an_execution_id_is_refused_and_changes_nothing`, `a_restart_crashes_the_running_attempt_once_and_requeues_the_task` | `crates/cortex-domain/src/orchestrator.rs` |
| 6 | `a_v2_objectives_file_becomes_executions_without_losing_an_attempt_or_a_field` (backup, campos desconhecidos, idempotência, recovery), `an_objectives_file_that_cannot_be_migrated_is_left_as_it_was`, `a_v1_objectives_file_is_migrated_once_with_a_backup_and_its_data_kept` | `crates/cortex-infrastructure/src/repositories.rs` |
| 5–6 | `objectives_written_before_executions_existed_load_with_the_same_state_after_a_boot` (boot real com um v2 semeado) | `crates/cortex-bootstrap/tests/orchestration.rs` |

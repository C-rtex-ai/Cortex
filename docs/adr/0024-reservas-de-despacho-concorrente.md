# ADR 0024 — Reservas de despacho concorrente

- **Status:** aceito e implementado (sessão 08 da sprint `Planning/sprint-orquestracao/`, decisões do usuário de 2026-10-23).
- **Data:** 2026-10-23
- **Contexto:** até aqui o teto `orchestrator.max_parallel_tasks` era contado só em `schedule`, sobre a leitura da rodada (ADR 0023). Nada o impunha na transição `READY → RUNNING`. Isso só era seguro porque existe uma única thread de dispatcher.
  - **Rodadas concorrentes reservavam Agents em vão.** Uma rodada com leitura velha decidia de novo uma Task que outra rodada já estava pegando. Ela fazia `READY → BUSY` num segundo Agent e o soltava quando `start_attempt` recusava. Com 8 rodadas simultâneas, o código anterior falha o teste novo em 4 de 8 execuções.
  - **Não havia teto por projeto nem por runtime.**
  - **O que existe (passo 1 do prompt):**
    - O "Resource Manager" é `ProcessSlots` (`resources.max_active_processes`): uma vaga por Session, tomada quando a Session abre. Um despacho não abre Session nem processo; o turno de um runtime por turno usa a vaga da Session.
    - O claim do Agent Manager é `request_busy` + `bind_execution`, atômico sob o lock do Agent Manager.
    - O claim da Task é `start_attempt`, atômico sob o lock do Orchestrator.
  - **Divergências do prompt.**
    - "Reserva com owner Execution e TTL": não há interface de reserva com TTL. A reserva é a própria Execution `RUNNING` (decisão 1).
    - "Chave de idempotência": é a leitura feita dentro da seção de claim (decisão 4), e não um campo novo.
  - **Fora deste ADR:** vaga de processo para a verificação (ADR 0020), timeout de turno (sessão 12), fairness por Objective.

## Decisões

### 1. A Execution é a reserva (decisão do usuário)

- **Sem contador novo.** Uma Task ocupa uma vaga exatamente enquanto sua Execution roda. `scheduler::Load` conta, a partir dos Objectives gravados, as Tasks `RUNNING` no total, por projeto e pelo runtime da Execution em curso.
- **Dono.** A Execution (`execution_id`). Ela também é dona do Agent `BUSY` (`current_execution_id`) e da ligação da Session.
- **Liberação.** Todo fim de Execution libera a vaga, porque a contagem só vê Executions que rodam. Nenhum caminho precisou mudar:
  - conclusão (com verificação, ADR 0020);
  - falha: retry após o backoff, ou `FAILED`;
  - cancelamento;
  - parada ou crash do Agent (`left_busy`);
  - reconciliação da rodada (`sweep`);
  - recovery do boot.
- **TTL e recuperação.** Nenhuma reserva vive em memória além da chamada que a faz. Um crash do Cortex não deixa reserva. O recovery do boot encerra as Executions sem processo, o que devolve as vagas.

### 2. Tetos (decisão do usuário)

| Chave | Padrão | Regra |
| --- | --- | --- |
| `orchestrator.max_parallel_tasks` | 2 | 1 a 32, como antes |
| `orchestrator.max_parallel_tasks_per_project` | ausente | opcional, 1 a 32 |
| `orchestrator.max_parallel_tasks_per_runtime` | ausente | opcional, 1 a 32 |

- **Valor de domínio.** `ParallelLimits` em `crates/cortex-domain/src/scheduler.rs`. Ausente quer dizer que só o teto global vale. Fora da faixa, o Core para com `config.invalid` nomeando o campo.
- **Ordem.** `Load::refusal` testa o teto global, depois o do projeto, depois o do runtime.
- **Runtime cheio no Router.** Os Agents de um runtime no teto são excluídos com `routing.runtime_at_limit` (momentâneo). A checagem é a última do filtro, então só marca Agents que de outro modo rodariam a Task. Outro runtime pode pegar a Task, e a decisão gravada mostra a exclusão.
- **Motivos de espera.** `waiting.project_limit` e `waiting.runtime_limit` (este nomeia o runtime). Uma Task sem Agent possível mostra o motivo do Router; depois vêm `parallel_limit`, projeto e runtime.

### 3. O Orchestrator impõe os tetos

- `Orchestrator::with_limits` guarda os tetos. `start_attempt` recusa (`Ok(None)`, nada muda) quando mais uma Task do projeto, no runtime do `AttemptStart`, passaria algum teto. A conta e a escrita acontecem sob o lock do Orchestrator.
- Toda Task só fica `RUNNING` por ali. Por isso os tetos valem para qualquer chamador e qualquer número de dispatchers; o scheduler só decide dentro deles.
- Um Orchestrator sem `with_limits` não tem teto (testes de domínio).
- A Application lê os tetos de `orchestrator.limits()`, um só dono. `OrchestrationConfig.limits` só os entrega na construção; `OrchestrationConfig.max_parallel_tasks` saiu.

### 4. Claim atômico na rodada

`Orchestration::round` passou a ter duas fases:

1. **Sob `claiming`:** leitura, `sweep`, `schedule` e, para cada `Dispatch`, o claim (`claim`): primeiro o Agent (`request_busy` + bind da Session), depois a Task (`start_attempt`). Um passo que perde a corrida desfaz o anterior.
2. **Fora do lock:** `instruct` de cada tentativa reservada. Confere que o Agent ainda a hospeda, conta o turno, confere o cancelamento e chama `send`.

- **Nenhum runtime é chamado com `claiming` preso.** Os eventos do claim (`agent.busy`, `routing.decision`, `task.started`) vão a subscribers que só gravam (TaskFacts) ou enfileiram (Hooks).
- **Ordem de locks:** `claiming` → `AgentManager.mutation` → `SessionRegistry.state`, e `claiming` → `Orchestrator.mutation`. Ninguém toma `claiming` segurando outro lock.
- **Idempotência.** A chave é a Task, na leitura feita dentro da seção: uma rodada decide só sobre o que as outras já reservaram. Um fato repetido só causa outra rodada, que encontra a Task `RUNNING`. Abaixo disso, `start_attempt` só aceita Task `READY`, vencida e dentro dos tetos.
- **Defeito no meio.** As tentativas da rodada são todas reservadas antes do primeiro `send`, então um pânico ao instruir uma não pode deixar as seguintes presas.
  - Um `send` que entra em pânico vira erro `orchestrator.instruct_panicked` (`Fatal`): o turno é devolvido, a tentativa termina `FAILED` e o Agent é liberado.
  - Um pânico em outro ponto de `instruct` encerra só aquela tentativa, como melhor esforço, e a rodada segue.

### 5. Superfícies

Sem mudança de formato: desktop e MCP já repassam `{code, message}`. As chaves e códigos novos estão em `docs/reference.md`, `docs/user-guide.md`, `docs/installation.md` e `docs/development.md`.

## Alternativas descartadas

- **Tabela de reservas em memória** (RAII como `ProcessSlots`, chave Task, dono Execution, TTL). Seria um segundo lugar contando capacidade, que teria de concordar com os estados gravados em cada transição. Recusada pelo usuário.
- **Só impor em `start_attempt`, sem seção de claim.** O teto valeria, mas rodadas concorrentes continuariam reservando Agents em vão.
- **Claim e `send` de cada atribuição sob o lock.** Chamaria o runtime com lock preso.
- **Teto por id** (`runtimes.<id>.max_parallel_tasks`, mapa por projeto). Mais configuração e validação, sem pedido.
- **Chave explícita `(task_id, nº da tentativa)` no `AttemptStart`.** Mudaria 12 construções e nunca dispararia com a seção de claim.

## Limites e riscos

- **Turno que trava.** Ele segura a vaga, o Agent e a Session até um cancelamento ou parada. O Supervisor da sessão 12 dá o timeout.
- **Uma thread em produção.** `claiming` só tem contenção nos testes ou se outro chamador de `round` aparecer.
- **Verificação sem vaga de processo.** O comando de verificação (ADR 0020) roda fora de `ProcessSlots`. Já era assim e não mudou.
- **Dados legados.** Uma Task `RUNNING` sem Execution em curso conta no total e no projeto, mas não em runtime algum.
- **Envio depois de todos os claims.** Um `send` lento atrasa o envio das outras tentativas da mesma rodada, que ficam `RUNNING` sem turno nesse intervalo. Antes elas esperavam `READY` pelo mesmo tempo.

## Evidência

| Bloco | Teste | Onde |
| --- | --- | --- |
| 2 | `a_project_at_its_ceiling_waits_while_another_project_still_runs`, `a_full_runtime_hands_the_task_to_another_runtime_then_says_which_one_is_full` | `crates/cortex-domain/src/scheduler/tests.rs` |
| 3 | `the_orchestrator_starts_no_attempt_past_a_ceiling_whoever_asks`, `concurrent_starts_never_pass_a_ceiling_and_start_each_task_once` (16 threads, tetos 4 e 2 por runtime) | idem |
| 1, 4 | `concurrent_rounds_claim_each_task_once_within_the_ceiling_and_progress_after_release` (8 rodadas simultâneas, depois rodadas extras a cada liberação; dependência respeitada; nada reservado no fim) | `crates/cortex-application/src/orchestration/tests.rs` |
| 2 | `a_runtime_at_its_ceiling_leaves_the_task_to_another_runtime_and_the_rest_say_why` | idem |
| 4 | `a_send_that_panics_fails_its_attempt_and_the_task_claimed_with_it_still_starts` | idem |
| 2 | `the_ceilings_per_project_and_per_runtime_are_optional_and_between_1_and_32` | `crates/cortex-infrastructure/src/config.rs` |
| 1 | testes existentes de crash, parada, cancelamento, shutdown e recovery do boot, sem mudança | `orchestration/tests.rs`, `crates/cortex-bootstrap/tests/` |

- **Mutação.** Sem a seção de claim e sem o teste de teto em `start_attempt`, `concurrent_rounds_claim_each_task_once_within_the_ceiling_and_progress_after_release` falhou em 4 de 8 execuções ("every claim became an attempt"). Com o código desta sessão, 0 de 8, e 0 de 15 numa rodada anterior. Com só a checagem de teto de `start_attempt` neutralizada, o teste de 16 threads iniciou as 8 Tasks (esperadas 4) e `the_orchestrator_starts_no_attempt_past_a_ceiling_whoever_asks` também falhou.
- **Resultados (2026-10-23).**
  - Testes por crate: domínio 299, aplicação 254, infraestrutura 147 + 2 + 32, MCP 69, adapters 48/55/73, desktop 51 + 1.
  - Bootstrap: `agents` 5, `architecture` 4, `control` 14, `hooks` 2 (+1 real ignorado), `kill_recovery` 21, `lifecycle` 7, `mcp` 32, `oauth` 8, `orchestration` 4, `runtime` 6 (+6 ignorados), `skills` 1, `tasks_mcp` 6, `verification` 8, `workspaces` 4; `opencode` só tem testes reais (2 ignorados).
  - Os três testes novos da aplicação repetidos 10 vezes, sem falha.
  - `cargo clippy --workspace --all-targets -- -D warnings` limpo. `rustfmt --check` limpo nos arquivos tocados. `git diff --check` limpo. Site de docs: `npm run build` e `npm run check` passam.
  - `cargo fmt --all --check` falha só em arquivos que esta sessão não tocou, os mesmos do ADR 0023: `runtimes.rs`, `setup.rs`, `domain/verification.rs` e os testes de Codex e OpenCode.
  - Não rodados: `cortex-bootstrap --test codex`, que o antivírus coloca em quarentena; Vitest, porque a UI não mudou.
- **Sem execução real de modelo.** Nenhuma das execuções de D-09 foi usada.

## Handoff

Próxima sessão (09): cooperação entre agentes por um canal controlado (Message Bus com escopo por projeto/Objective). As reservas desta sessão não mudam: uma mensagem não pode iniciar Task fora de `Orchestration::round`, e toda Task continua entrando em `RUNNING` só por `start_attempt`.

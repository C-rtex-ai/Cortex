# ADR 0028 — Supervisor de execução: prazo, heartbeat, retry com jitter e fencing

- **Status:** aceito e implementado (sessão 12 da sprint `Planning/sprint-orquestracao/`, decisões do usuário de 2026-10-27; issue Linear WIT-12).
- **Data:** 2026-10-27
- **Contexto:** uma Execution `RUNNING` não tinha prazo. Um turno preso segurava para sempre o Agent `BUSY`, o slot de processo, o lease de `paths` (ADR 0027) e o teto de paralelismo (ADR 0024). O que já existia e foi reusado (passo 1 do prompt):
  - **Retry:** `RetryPolicy` (teto `max_retries`, backoff `backoff_ms × 2^(n-1)` limitado por `max_backoff_ms`, classes `retry_on`), `retry_decision`/`next_after`/`end_attempt` no `Orchestrator`, e `FailureClass` (`Retryable`, `Fatal`, `UserActionRequired`). Cada retry já era uma Execution nova (ADR 0022). Faltava o jitter.
  - **Idempotência:** `finish_attempt` devolve `Ok(None)` para uma Execution desconhecida ou já terminada. Um fato tardio não muda nada.
  - **Parada de um Agent:** `stop_agent_of_attempt` (`request_stop_if` condicionado a o Agent ainda hospedar a Execution, depois `close_session`), o mesmo caminho do cancelamento quando o interrupt falha.
  - **Serviço com thread:** o `IdleMonitor` (start pausado, `resume` no `READY`, `pause` no `DRAINING`, `stop` antes do `STOPPED`, `Drop`).
  - **Recovery:** o boot encerra toda Execution `RUNNING` como `CRASHED` (`recovery.cortex_restart`), então nada do supervisor precisa sobreviver a um restart.
  - **Divergência do prompt:** o plano fala em "estado `unknown`". Não há campo novo na Task nem na Execution para ele: `unknown` é o veredito (`Liveness::Unknown`) de uma Execution cujo runtime não declara `heartbeat`, e vai nos logs do veredito. Mostrá-lo nos painéis é da sessão 16.

## Decisões

### 1. Prazo: `timeout_secs` na Task (decisão do usuário)

- **Campo opcional e aditivo** em `Task` (`timeout_secs`), com limites de 10 s a 86400 s (`supervision::TIMEOUT_SECS_RANGE`), validado em `Objective::plan` (`validation.invalid_objective`). Não grava nada quando ausente, então `objectives.json` continua schema 3.
- **Contado do início da Execution**, o que inclui o preparo do worktree (o handoff da ADR 0027 deixou o checkout lento para o supervisor). Um checkout lento estoura o prazo da mesma forma que um turno travado (ver os limites).
- **Sem prazo implícito.** Sem `timeout_secs` e sem heartbeat a Execution não é supervisionada: nada mata trabalho legítimo por um valor que o Cortex escolheu. Fora de escopo, e dito aqui: padrão global em `config.json` e padrão em `behaviors.json`.
- **Superfície:** `create_objective` aceita `timeout_secs` por Task e a Task o mostra (`docs/reference.md`). O desktop não declara prazo.

### 2. Heartbeat: capability e evento, só em memória (decisão do usuário)

- **Contrato:** `RuntimeCapabilities::heartbeat` e `RuntimeEvent::Heartbeat`. Um runtime que declara a capability reporta uma batida pelo menos a cada 30 s (`HEARTBEAT_INTERVAL_SECS`) enquanto um turno roda, nunca depois do `TurnEnded`. Entrou sem mudar a versão do contrato (como `skills`, `context_handoff` e `workspace_isolation`).
- **Janela:** 3 batidas perdidas, 90 s sem nenhuma (`HEARTBEAT_WINDOW_SECS`), contados da última batida ou, sem nenhuma, do início da Execution. Constantes documentadas, como os limites da ADR 0025.
- **Em memória, atada à Execution.** `SessionRegistry::record_heartbeat` guarda a hora da batida só na sessão `ACTIVE` com uma Execution ligada, e `bind_execution` e `unbind` a zeram. `heartbeat_of(agent, execution)` só responde para a Execution ligada. Uma batida de outra sessão, de uma sessão que acabou ou de uma Execution anterior não conta. Nada é publicado nem gravado: uma batida não é evento do barramento.
- **Nenhum adapter real declara** (Claude Code, Codex e OpenCode). Nenhum stream-json, `exec --json` ou ACP promete batida periódica, e um pensamento longo e silencioso é normal. Declarar seria simular compatibilidade (invariante 6). Só o fake (`FakeRuntime::heartbeating`) declara. Tratar qualquer saída como batida foi descartado pelo mesmo motivo: ausência de batida não é falha.
- **`unknown`:** o veredito de uma Execution cujo runtime não declara `heartbeat` (`Liveness::Unknown`). Só o prazo declarado a encerra.

### 3. O veredito é uma função pura (`cortex-domain/src/supervision.rs`)

`Watch { started_at, timeout_secs, beat }.assess(now)` devolve `Assessment { liveness, breach, next_in_ms }`:

- `breach` é o primeiro limite vencido (`Deadline` ou `HeartbeatLost`), e `next_in_ms` o tempo até o limite mais próximo ainda não vencido, que é quando o supervisor acorda.
- `Liveness`: `Alive` (batida dentro da janela), `Stalled` (declara heartbeat e passou da janela), `Unknown` (não declara).
- Relógio antes do início e somas que estouram são saturados; nada entra em pânico.

### 4. O supervisor é um serviço (`cortex-application/src/supervisor.rs`)

- **Thread, ciclo de vida e shutdown:** uma thread por Core, como o `IdleMonitor`. Nasce pausada, `resume` no `READY`, `pause` no `DRAINING` (espera a rodada em curso, até 30 s) e `stop` antes do `STOPPED`, que a termina e a espera (`join`), sem juntar a si mesma. `Drop` também a para. A rodada em andamento é um caso de uso admitido (`Access::Write`), então o `DRAINING → STOPPED` a espera e um desligamento a recusa.
- **Acorda** quando uma Task começa (`task.started`, uma Execution nova a cronometrar) e no limite mais próximo. Uma batida não acorda: a rodada que acorda no limite antigo vê a batida nova e calcula o próximo.
- **A rodada não guarda nada.** Lê as Executions, as batidas e o relógio do Core e decide. Duas rodadas que se sobrepõem concordam. Como no `IdleMonitor`, o relógio é injetado: o teste move o `FakeClock` e roda `supervise_executions()` ele mesmo.
- **Quem não é visto:** uma Execution com verificação aberta é do Verifier, que tem timeout próprio (ADR 0020, até 3600 s).

### 5. Ao estourar: encerra a Execution e depois para o Agent (decisão do usuário)

Na ordem, em um caso de uso só, sob um correlation id:

1. **`finish_attempt`** com `FAILED` (prazo) ou `CRASHED` (heartbeat), classe `Retryable`, causa `supervisor.deadline_exceeded` ou `supervisor.heartbeat_lost`. A reserva (tetos, lease) é liberada na mesma escrita e a falha conta para o teto de retries.
2. **`stop_agent_of_attempt`**: para a sessão do Agent (mata a árvore de processos, devolve o slot). O Agent fica `STOPPED` como numa parada do usuário; reiniciá-lo é do operador. O worktree de uma Task isolada não é tocado: o retry o reabre depois de provar a identidade (ADR 0027).

A ordem é o ponto. Parar primeiro faria o Orchestrator ver o Agent deixar `BUSY` e encerrar a tentativa como `CANCELLED`, que não gasta retry: o mesmo turno preso voltaria para sempre. Um passo que não aconteceu (erro, pânico) é feito pela rodada seguinte, que para todo Agent ainda `BUSY` com uma Execution encerrada por uma causa `supervisor.*`.

### 6. Retry: teto, backoff com jitter injetável, nova Execution

- **Teto e nova Execution** são os da ADR 0022: `failures <= max_retries`, e cada retry é uma Execution com id novo e `parent_execution_id`. Esgotado o teto, a Task fica `FAILED` (`task.retries_exhausted`) e os dependentes `task.dependency_failed`.
- **Jitter:** `JitterPort::permille()` (0 a 1000), implementado por `SystemJitter` (fonte aleatória do SO, via `uuid`), `NoJitter` (padrão do `Orchestrator`) e `FixedJitter` (testes). `RetryPolicy::jittered_delay_after` tira da espera até metade dela (`JITTER_SPREAD_PERMILLE = 500`), nunca soma: `max_backoff_ms` continua valendo. Vale para todo retry (verificação, crash, supervisor), porque todos passam por `end_attempt`. O `not_before` gravado e o evento já dizem a hora final.

### 7. Falha não repetível ou potencialmente destrutiva (decisão do usuário)

- **Não repetível** (`Fatal`, `UserActionRequired`, classe fora de `retry_on`) segue como na ADR 0011: `FAILED`, sem retry, sem laço.
- **Potencialmente destrutiva:** o supervisor encerrou a tentativa de uma Task que **declara `paths` e não roda em worktree** (`Task::writes_shared_folder`). O que ela escreveu antes de travar não está em worktree nenhum, e um retry automático empilharia escrita parcial sobre escrita parcial na pasta do usuário. A Task vai a `BLOCKED` (`next_after`, causa `supervisor.*`), sem retry agendado. A pessoa decide pelas ações que já existem (`retry_task`, `approve_task`, `cancel_task`), e os dependentes esperam (`waiting.dependency_blocked`), não falham. Task isolada (retoma no mesmo worktree) ou sem `paths` repete normalmente.
- **Sem laço:** cada retry por pessoa que estoura de novo bloqueia de novo, porque a regra vem antes de `was_retried_by_a_person`.

### 8. Fencing: o token é o `ExecutionId`

Não há contador de geração novo. Uma Execution tem id único, nunca reusado (`execution.duplicate_id`), e um retry é uma Execution nova:

- **Fato tardio:** todo fato nomeia a Execution (`session.turn_*`, batida, veredito). `finish_attempt`/`begin_verification` conferem sob o lock do Orchestrator que ela ainda roda; senão não fazem nada.
- **Cancelamento vence:** quem encerra a Execution primeiro vence; o outro acha `Ok(None)` e **não para o Agent**, que pode estar com outra Task (`request_stop_if` só para quem ainda hospeda aquela Execution).
- **Batida velha:** `heartbeat_of` só responde para a Execution ligada, e `bind_execution` zera a batida, então a batida de uma Execution não prolonga a seguinte.
- **Duas observações simultâneas:** oito rodadas ao mesmo tempo produzem um veredito, um evento e uma parada.
- **Crash:** o recovery do boot encerra a Execution uma vez (`recovery.cortex_restart`) e conta uma falha. O supervisor só vê Executions `RUNNING`, então não encerra de novo.

### 9. Eventos e logs

Nenhum tipo de evento novo. O veredito aparece como a transição da Task que já existe (`task.ready`, `task.blocked` ou `task.failed`, com `cause_code`, `reason`, `execution_id`, `attempt_outcome` e `not_before`) e o `agent.stopping` do Agent, todos com o **mesmo correlation id** do log `supervisor.execution_ended` (`execution_id`, `task_id`, `agent_id`, `cause`, `liveness`, `waited_secs`, `timeout_secs`). O texto da causa é montado pelo supervisor (nunca saída do agente, nem a descrição da Task), então não leva segredo.

## Alternativas descartadas

- **Interromper primeiro, parar depois:** um turno travado quase sempre ignora o interrupt, e o escalonamento é uma etapa a mais para o mesmo resultado.
- **Só encerrar a Execution:** o turno preso continuaria escrevendo sem dono.
- **Padrão de prazo em `config.json` ou `behaviors.json`:** exige escolher um valor e mexe em mais três superfícies; o prazo declarado por Task basta para a sessão.
- **Todo estouro vira `BLOCKED`:** o supervisor nunca recuperaria sozinho uma execução parada. **Nunca bloquear:** o retry automático de uma Task que escreve na pasta compartilhada empilha escrita parcial.
- **Tratar saída do agente como batida:** um pensamento longo é silêncio, não falha.
- **Contador de geração por sessão:** o `ExecutionId` já é único e imutável.
- **Estado `unknown` gravado:** seria dado derivado do relógio e do runtime, e duplicaria o que a rodada calcula.
- **Persistir a batida:** o recovery encerra toda Execution no boot; gravar a cada 30 s só amplificaria a escrita de `objectives.json`.

## Limites e riscos

- **Nenhum adapter real declara `heartbeat`.** Em produção só o prazo declarado supervisiona, e só se a Task o declarar. O resto fica `unknown`.
- **O Agent fica `STOPPED` depois de um estouro.** Se não houver outro Agent elegível, a Task espera (`waiting.no_eligible_agent`) até alguém reiniciá-lo. Reinício automático de Agent não existe.
- **A reserva sai antes do processo estar morto.** A Execution termina (e o lease com ela) antes de `close_session` acabar, como já acontece no cancelamento. A janela vai até a graça do runtime, e uma árvore que não morre deixa o Agent `CRASHED` (`process could not be ended`) com o slot liberado (ADR 0005).
- **O prazo inclui o preparo do worktree.** Uma Task com prazo curto pode estourar no primeiro checkout de um repositório grande. O supervisor encerra a Execution (e solta a reserva) mas não interrompe o checkout: a thread do dispatcher só volta quando o `CommandPort` devolver (600 s no máximo), vê que a tentativa acabou e a abandona. O worktree que ficou pronto nesse meio-tempo não é gravado como dono daquela Execution; o retry prova a identidade dele de novo pelo Git (ADR 0027 §5).
- **`BLOCKED` só para quem declara `paths`.** Uma Task que escreve na pasta sem declarar não é reconhecida, como o lease (ADR 0027): o Cortex não é sandbox (D-08).
- **Rodada e `turn_completed` ao mesmo tempo:** se o prazo venceu e o turno acabou no mesmo instante, quem pegar o lock primeiro decide. O turno que perde é descartado, mesmo tendo acabado bem. É a semântica de prazo.
- **Thread e relógio:** a thread dorme em tempo real até o limite calculado pelo relógio do Core. Se o relógio do sistema for ajustado, o veredito vem na rodada seguinte (no pior caso, no próximo `task.started`).
- **Painel e MCP:** nenhum campo de liveness ou de prazo restante nas superfícies (sessão 16).
- **Duplicação:** a mecânica de thread (`Mode`, `Signal`, `run`) agora existe em três lugares (dispatcher, idle monitor, supervisor). Unificá-la é uma refatoração à parte.

## Evidência

- **Testes novos.**
  - **Domínio (13):**
    - `supervision.rs` (6): sem heartbeat nem prazo é `unknown` e nunca vence; o prazo vence exatamente no instante e não antes; janela de batida e a batida que a rearma; a primeira causa vencida e o próximo instante mais próximo; relógio antes do início sem estouro; causas estáveis.
    - `task.rs` (3): jitter nunca soma e tira no máximo metade; `timeout_secs` guardado, ida e volta do JSON e limites; `writes_shared_folder`.
    - `orchestrator.rs` (3): jitter encurta a espera de todo retry; falha do supervisor repete dentro do teto como Execution nova e depois falha, e um fato tardio não muda nada; falha do supervisor bloqueia a Task que escreve na pasta e repete as outras.
    - `session.rs` (1): a batida só conta para a Execution ligada à sessão de onde veio.
    - `runtime.rs`: nome declarado da capability.
  - **Infraestrutura (1 novo, 1 estendido):** `SystemJitter` na escala e variando; o teste de ida e volta de `objectives.json` passou a declarar `timeout_secs` e a conferi-lo no arquivo e relido.
  - **Aplicação (`supervisor/tests.rs`, 11):**
    - prazo exato, Agent parado, slot devolvido, correlation id único e sem texto da Task;
    - retries com backoff dobrado e jitter, nova Execution, teto e dependentes;
    - heartbeat atrasado, rearmado, perdido, runtime sem heartbeat intocado e batida tardia;
    - veredito velho depois de cancelamento (Agent já com outra Task) sem efeito;
    - fim do turno tardio sem ressuscitar;
    - oito rodadas simultâneas, um veredito;
    - `BLOCKED` sem laço e saída por pessoa;
    - lease, slot e worktree de Task isolada (retry no mesmo worktree);
    - passo que faltou concluído pela rodada seguinte;
    - restart com o prazo vencido (uma falha, nenhum veredito);
    - thread própria e shutdown determinístico.
  - **Bootstrap (`tests/supervisor.rs`, 1):** composição real, relógio do sistema e a thread do supervisor; um turno preso numa Task de `timeout_secs` 10 e `max_retries` 0 termina `FAILED` no prazo (não antes), o Agent fica `STOPPED` com a sessão parada uma vez, o registro `supervisor.execution_ended` sai uma vez e sem texto da Task, `objectives.json` guarda o prazo e a Execution, e o `shutdown` volta em menos de 10 s com o supervisor dormindo sem limite.
- **Mutação.** Três, restauradas em seguida:
  - parar o Agent antes de encerrar a Execution: 8 dos 11 testes do supervisor falham (a Execution vira `CANCELLED` e não gasta retry);
  - não zerar a batida ao ligar e ao desligar a Execution: o teste da sessão falha;
  - sem a regra de bloqueio de `next_after`: o teste do `Orchestrator` e o do supervisor falham.
- **Resultados (2026-10-27).**
  - `cargo test --workspace --exclude cortex-bootstrap --no-fail-fast`: tudo passou. domain 364 (351 antes), application 286 (275), infrastructure 169 + 2 + 32 (168 + 2 + 32), mcp 69, desktop 51 + 1, adapters Claude Code 48, Codex 56, OpenCode 73.
  - `cargo test -p cortex-bootstrap --lib --no-fail-fast` com os 17 binários de integração menos `codex` (antivírus): tudo passou. Mais `--test supervisor` (novo): 1 teste, 13,5 s, por esperar um prazo real de 10 s.
  - `cargo clippy --workspace --all-targets -- -D warnings`: limpo.
  - `rustfmt` nos arquivos tocados: limpo, menos 4 linhas antigas de `cortex-application/src/lib.rs` (a ordem de `MAX_OUTPUTS_PER_TASK`), que já estavam assim e não foram mexidas.
  - `git diff --check`: limpo.
- **Não feito.** Nenhuma execução com modelo real (D-09): nenhum runtime real declara `heartbeat`, e o prazo foi exercitado com o runtime fake. O teste com o binário real do Codex (`tests/codex.rs`) não roda nesta máquina por causa do antivírus.

## Handoff

Próxima sessão (13): rotear por capabilities e saúde/carga com justificativa. Pontos de partida:

- **`heartbeat` é uma capability** (`RuntimeCapabilities::heartbeat`, nome `heartbeat` em `declared()`). Falta o Router poder exigi-la (`KNOWN_REQUIREMENTS`) ou preferi-la; hoje nenhum adapter a declara.
- **Saúde e carga:** o supervisor já deixa um Agent `STOPPED` depois de um estouro. Um Agent que estoura repetidamente é um sinal de saúde que o Router ainda não lê.
- **Motivo observável:** o veredito do supervisor tem `liveness` e a causa nos logs e nos eventos da Task; o Router pode citá-los no `RoutingDecision`.

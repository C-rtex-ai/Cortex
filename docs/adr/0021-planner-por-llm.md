# ADR 0021 — Planner por LLM com rascunho validado (F14)

- **Status:** aceito e implementado (sessão 05 da sprint `SPRINT_CORE_ORCHESTRATION.md`, decisões do usuário de 2026-10-21).
- **Data:** 2026-10-21
- **Contexto:** o ADR 0011 deixou o Planner de fora: quem chama `create_objective` lista as Tasks. A F14 (`Plan.md` §5.2, D-10) pede que um objetivo em texto vire um `ObjectiveDraft` validado, com 1 a 10 Tasks, dependências e critérios de entrada. O planner não cria nada. Só uma chamada explícita de `create_objective` cria o Objective.
  - Fora deste ADR: planner que executa Tasks, mais de um provider, mudança de estados de Task, UI.

## Decisões

### 1. Porta

`PlannerPort` (`crates/cortex-domain/src/ports.rs`):

- `propose(goal, project, correlation_id) -> Result<String, CortexError>` devolve a resposta bruta do runtime, sem checagem;
- `stop()`: o Core está parando. Um `propose` em curso devolve `planner.cancelled` e encerra a sessão do runtime; os seguintes falham na hora.

### 2. Parser e validação no domínio

`ObjectiveDraft::from_plan(raw, project_id, correlation_id)` (`crates/cortex-domain/src/task.rs`):

- **JSON estrito.** A resposta é um único objeto JSON e nada mais, com espaço em branco permitido nas pontas. Texto antes ou depois (cerca de código incluída), campo desconhecido (`deny_unknown_fields`) ou tipo errado viram `planner.invalid_plan` (categoria `Integration`).
- **Formato.** `{"title", "tasks": [{"key", "title", "description"?, "type"?, "priority"?, "depends_on"?, "requirements"?}]}`. São os campos de `create_objective` que um planner pode escolher. `type` e `priority` são lidos por `TaskType::parse` e `TaskPriority::parse`.
- **As mesmas regras de criação.** `ObjectiveDraft::validate` roda `Objective::plan` inteiro sobre uma cópia, com ids descartados, e joga o resultado fora. A validação existente é reaproveitada, não reescrita: título, 1 a 10 Tasks, chaves únicas, dependência dentro do rascunho, sem ciclo, campos, `requirements` conhecidos. Os erros são os de `create_objective`: `validation.invalid_objective`, `task.unknown_dependency` e `task.dependency_cycle`.
- **Critérios de entrada** (decisão do usuário): `depends_on` e `requirements`, campos que já existem e travam o início da Task. O critério de aceite fica com a F09 (sessão 13).
- **O rascunho não nomeia Agent nem hook e não fixa `max_retries`.** O `create_objective` aplica os behaviors quando o rascunho é criado.
- **Objetivo.** `parse_goal` apara o texto e exige de 1 a 20.000 caracteres, pelo menos um visível, sem caracteres de controle além de quebras de linha e tabulação.

### 3. Adapter pelo contrato `AgentRuntime`

`RuntimePlanner` (`crates/cortex-infrastructure/src/planner.rs`), decisão do usuário:

- **Sessão estruturada.** Busca no registro o runtime de referência (`claude-code`, D-01) e exige `turn_completion`; sem ele, `planner.unavailable`. Abre uma sessão estruturada na raiz do projeto, espera o handshake, envia o prompt fixo com o objetivo no fim e espera um turno. A resposta é o `result` de `TurnOutcome::Completed`.
- **Caminho de processo.** O processo é lançado pelo Process Manager (`ProcessPort`) através do adapter do Claude Code (`claude -p --input-format stream-json --output-format stream-json --verbose --permission-prompts none`). O módulo de infraestrutura não conhece nenhum flag de CLI.
- **Sem credencial.** A sessão não recebe variáveis de ambiente. Sem `CORTEX_MCP_TOKEN`, o planner não alcança `create_objective` nem nenhuma outra ferramenta. Com `--permission-prompts none`, escrita e comandos que pedem aprovação são negados; leitura do projeto é permitida.
- **Tempo.** `PLAN_TIMEOUT` = 300 s, contados do início da sessão, viram `planner.timed_out`. Turno com falha ou processo encerrado antes da resposta viram `planner.failed`. A sessão é parada em qualquer desfecho.
- **Dono do processo.** `agent_id = "planner"` e uma `SessionId` nova, que nenhum registro conhece (ver Limites).

### 4. Desligamento

`advance_lifecycle(DRAINING → STOPPED)` chama `planner.stop()` antes de esperar os casos de uso em voo. Um planejamento em curso percebe o pedido em até 100 ms, devolve `planner.cancelled` e para a sessão. Sem isso, o desligamento esperaria até 5 minutos.

### 5. Caso de uso e autorização

- **`plan_objective(_as)`** (`crates/cortex-application/src/orchestration.rs`): valida o objetivo e o projeto (`project.not_found`) e chama o planner fora de qualquer lock do Core. Depois lê e valida o rascunho e registra `orchestrator.objective_planned`. Nada é gravado.
- **`Action::PlanObjective`**, classe `Control`: inicia uma sessão de runtime e gasta um turno a cada chamada. Só o usuário pode chamar; agentes e hooks recebem `permission.denied`.

### 6. Ferramenta MCP

`plan_objective {project_id, goal}` devolve `{draft}` no formato exato dos argumentos de `create_objective`. O cliente revisa o rascunho e o passa, sem mudança ou editado, a `create_objective`. Anotação: não read-only, não destrutiva. Documentada em `docs/reference.md`.

## Alternativas descartadas

- **Linha de comando própria em infraestrutura** (`claude -p --output-format text`): duplicaria a resolução do executável e os flags que só `cortex-runtime-claude-code` conhece.
- **`CommandPort` (comandos curtos do setup):** não tem stdin, corta linhas em 400 caracteres, e o texto da pessoa iria para a linha de comando.
- **Extrair a validação de `Objective::plan` em funções novas:** reescreveria a validação. `validate` reaproveita `plan` inteiro.
- **Campo novo de critério em `TaskDraft`:** anteciparia a F09 e mudaria `objectives.json`.
- **Planner sem `stop`:** um planejamento em voo seguraria o desligamento por até 5 minutos.

## Limites e riscos

- **Processo com dono sintético.** A tela de processos mostra o planner como agente `planner` de uma Session que não existe no registro. Está marcado `shortcut:` em `planner.rs`.
- **Resposta inválida é recusada, não corrigida.** Uma resposta com cerca de código ou texto em volta é recusada. A pessoa planeja de novo ou lista as Tasks.
- **Injeção de prompt pelo objetivo.** O efeito máximo é um rascunho estranho ou inválido, que a pessoa revisa antes de criar. O planner não tem credencial nem permissão de escrita.
- **Handshake não interrompível.** O `stop` não interrompe o `wait_ready` da sessão, que dura segundos.
- **Execução real pendente.** Nenhuma execução real do planner foi feita: DA-2 não autorizado no índice. O prompt fixo ainda não foi testado contra o Claude Code.
- **Sem UI.** O planner é acessível só pelo MCP e pela API.

## Evidência

| Bloco | Teste | Onde |
| --- | --- | --- |
| 2 | `a_planner_answer_becomes_a_draft_the_creation_rules_accept`, `a_planner_answer_that_is_not_exactly_one_known_object_is_refused`, `a_planner_draft_obeys_every_rule_of_creation`, `a_goal_is_trimmed_and_must_say_something` | `crates/cortex-domain/src/task.rs` |
| 3 | `one_turn_answers_raw_with_the_fixed_instruction_and_the_session_ends`, `a_planner_that_does_not_answer_in_time_fails_and_its_session_ends`, `text_around_the_json_is_refused_and_a_failed_turn_is_an_error`, `without_a_reference_runtime_that_reports_turns_there_is_no_planner`, `stopping_the_planner_ends_the_turn_in_progress_and_refuses_new_ones` | `crates/cortex-infrastructure/src/planner.rs` |
| 4 | `a_planned_draft_stores_nothing_until_create_objective_gets_it`, `a_plan_that_fails_or_breaks_a_creation_rule_creates_nothing` (timeout sem Task criada), `only_the_user_may_plan_and_the_shutdown_stops_the_planner` | `crates/cortex-application/src/orchestration/tests.rs` |
| 4 | `a_planned_draft_creates_nothing_until_create_objective_gets_it_unchanged` (`objectives.json` inalterado; o mesmo rascunho cria o Objective pelo MCP) | `crates/cortex-bootstrap/tests/tasks_mcp.rs` |
| 4 | `plan_objective_takes_a_project_and_a_goal_only`, catálogo, anotações e `the_reference_documents_every_tool_and_every_parameter` | `crates/cortex-mcp/src/tools.rs` |

Execuções e resultados: `Planning/baseline.md`, "Execução da sessão 05 (F14)".

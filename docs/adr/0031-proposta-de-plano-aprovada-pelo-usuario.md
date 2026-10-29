# ADR 0031 — Planner com proposta de plano aprovada pelo usuário

- **Status:** aceito e implementado (sessão S14 da sprint `Planning/sprint-orquestracao/`, 2026-10-29; issue Linear WIT-15).
- **Data:** 2026-10-29
- **Contexto:** o planner da F14 (ADR 0021) devolve um rascunho que o cliente passa a `create_objective`. Nada o guarda, nada o audita, e quem o revisa não tem onde registrar a edição ou a recusa. O texto do planner vem de um modelo que leu o projeto, então é dado não confiável: ele não pode iniciar trabalho. A S14 pede um modo de proposta: o DAG fica guardado à parte, é revisado, editado e aprovado por uma pessoa, e só essa aprovação cria o Objective.
  - Fora deste ADR: tela de revisão (a edição do DAG fica para a sessão de controle, S15), pausa/cancelamento/reatribuição de Objectives, mais de um provider, nova estimativa que o Core use.
  - O usuário decidiu nesta sessão (AskUserQuestion, todas as opções recomendadas aceitas): Core + MCP + comandos Tauri, sem tela nova; cada versão imutável em `proposals.json`; estimativa `small|medium|large` só na proposta; `plan_objective` da S05 fica como está.

## Decisões

### 1. A proposta é uma revisão imutável (`cortex-domain/src/proposal.rs`)

`Proposal` guarda `proposal_id`, `project_id`, `goal`, `revision`, `previous`, `plan`, `source`, `created_at`, `correlation_id`, `state` e `resolution`.
- **Conteúdo imutável.** `plan`, `source` e `goal` nunca mudam depois de gravados. Só o estado muda, uma vez: `pending` vira `approved`, `rejected` ou `superseded`.
- **`Resolution`** diz quem (`by`: `user` ou `client:<id>`), quando (`at`), por quê (`reason`, só na rejeição), qual Objective (`objective_id`, só na aprovação) e qual revisão a substituiu (`replaced_by`).
- **`source`** é `planner {runtime, model}` ou `operator`. O adapter só sabe o runtime (`PlannerPort::origin`, `claude-code`); o modelo fica `null` porque a sessão do planner não escolhe um (ver Limites).
- **`ProposalLog`** é o dono das transições, como o `MessageLog` do bus: `propose`, `edit`, `reject`, `approve`, `pending_proposal` (o motivo de uma recusa), `check` (consistência de um arquivo lido) e `prune`.
- **Editar** cria a revisão N+1 (`source` `operator`, `previous` = a editada) e marca a editada `superseded`. **Rejeitar** e **aprovar** decidem a revisão para sempre. Editar, rejeitar ou aprovar uma revisão já decidida falha: `proposal.superseded` (nomeia a revisão que a substituiu) ou `proposal.already_decided` (nomeia o Objective, se foi aprovada).

### 2. O que a proposta guarda e o que ela não pode guardar

`Plan` = `title` + Tasks com `key`, `title`, `description`, `type`, `priority`, `depends_on`, `requirements` e `estimate`.
- **Sem política.** Não há campo para Agent, `paths`, `outputs`, `timeout_secs`, `model`, `max_retries`, permissão, lista de comandos nem worktree. O parser (`PlanInput`/`TaskInput`) usa `deny_unknown_fields`: qualquer um deles faz a resposta ser recusada. `Plan::draft` produz um `ObjectiveDraft` sem Agent, sem path, modelo ou timeout e com a política de retry padrão.
- **A política de worktree é da pessoa.** A capability `workspace_isolation` decide onde a Task escreve (ADR 0027). Uma resposta do planner que a peça em `requirements` é `planner.invalid_plan`, e o prompt do planner nem a oferece. Uma edição da pessoa pode pedi-la.
- **Estimativa declarativa.** `estimate` é `small`, `medium` ou `large`, opcional. Informa quem revisa e nada mais: a Task não ganha campo (`objectives.json` não muda), não vira timeout, prioridade nem entra no roteamento. A aprovação a descarta.
- **A validação é a de `create_objective`.** `Plan::validate` roda `ObjectiveDraft::validate` (que roda `Objective::plan`): título, 1 a 10 Tasks, chaves únicas, dependência dentro do plano, sem ciclo, tamanhos de campo e `requirements` conhecidos. Roda no domínio antes de qualquer gravação, tanto na proposta quanto na edição.
- **Limites de entrada e saída.**
  - objetivo: 1 a 20.000 caracteres (`parse_goal`);
  - resposta bruta do planner: no máximo 256 KiB (`MAX_PLAN_BYTES`), recusada antes de virar JSON;
  - no máximo 20 propostas `pending` (`proposal.too_many_pending`);
  - o registro guarda as pendentes e as 200 decididas mais novas (`MAX_FINISHED_KEPT`; as mais antigas saem na próxima escrita);
  - motivo de rejeição: 500 caracteres, sem caracteres de controle.
- **`ObjectiveDraft::from_plan` passou a delegar a `Plan::parse`**, então `plan_objective` (S05) ganhou a recusa de `workspace_isolation` e o limite de bytes. O formato, os códigos e os testes dele não mudaram.

### 3. Casos de uso (`cortex-application/src/proposals.rs`)

- **`propose_objective_as`** (`Action::ProposeObjective`, Control): `parse_goal`, projeto, `planner.propose` (sem nenhum lock do Core, pode levar 5 min), `Plan::parse`, `ProposalLog::propose` sob o lock próprio do registro, fato `proposal.created`. Nada toca o Orchestrator.
- **`list_proposals_as`** (`ListProposals`, Read): filtra por id, projeto e estado. Um Agent pode ler.
- **`edit_proposal_as`** (`EditProposal`, Write) e **`reject_proposal_as`** (`RejectProposal`, Write): `change_proposals` carrega o registro, aplica a mudança, poda e grava, tudo sob o lock `proposal_writer`. Uma recusa não grava nada.
- **`approve_proposal_as`** (`ApproveProposal`, Control): sob o mesmo lock, lê a proposta `pending`, monta o `CreateObjectiveRequest` só com os campos do plano e chama `create_objective_in`, o corpo de `create_objective` (extraído de `create_objective_as`, sem mudar o que ele faz), depois grava `approved` com o `objective_id`. É o mesmo caso de uso: projeto existe, `requirements`, behaviors de retry, Tasks sem dependência viram `READY` só agora. Se a criação falha, a proposta continua `pending`. A aprovação dupla ou concorrente cria um Objective só: a segunda vê `approved` sob o lock e recebe `proposal.already_decided`.
- **Permissões.** Só o usuário (desktop ou cliente OAuth) propõe, edita, rejeita e aprova. Agents e hooks recebem `permission.denied`, como em `plan_objective`. A saída do planner não passa por nenhuma permissão, nenhuma lista de comandos nem política de worktree: não há campo por onde chegar a elas.
- **Fatos** (`event_types`): `proposal.created`, `proposal.edited`, `proposal.approved`, `proposal.rejected`, com ids, revisão, estado, origem, Objective e quem decidiu. Nunca o texto do plano nem o motivo.

### 4. Persistência

`ProposalRepository` (`load`/`save` do registro inteiro, como o `MessageRepository`) e `FileProposalRepository`: o registro `proposals` (`proposals.json`, `schema_version` 1, `{"proposals": [...]}`). `deny_unknown_fields` em tudo e `ProposalLog::check` (ids únicos, resolução exatamente onde o estado a exige) fazem um arquivo adulterado ser `storage.corrupt_record`, nunca um default silencioso. `InMemoryProposalRepository` está em `cortex-domain::testing`.

### 5. Superfícies

- **MCP, 5 tools** (27 no total): `propose_objective {project_id, goal}`, `list_proposals {proposal_id?, project_id?, state?}`, `edit_proposal {proposal_id, title, tasks[]}`, `approve_proposal {proposal_id}`, `reject_proposal {proposal_id, reason?}`. O `plan` do resultado tem a forma dos argumentos de `edit_proposal`. Os esquemas são fechados e `deny_unknown_fields` recusa `assigned_agent_id`, `paths`, `timeout_secs`, `model` etc. antes de chegar ao Core. `proposal.not_found` é `not_found`; `proposal.superseded`, `proposal.already_decided` e `proposal.too_many_pending` são `state_conflict`. Documentadas em `docs/reference.md` (com o objeto Proposal) e contadas em `README.md`, `development.md` e `user-guide.md`.
- **Tauri:** `propose_objective`, `list_proposals(project_id?)`, `edit_proposal(proposal_id, plan)`, `approve_proposal`, `reject_proposal(proposal_id, reason?)`, com `ProposalDto`/`ApprovedProposalDto`. Sem tela: o cliente TypeScript e a revisão visual do DAG ficam para quando a S15 trouxer o painel de controle do Objective.

## Alternativas descartadas

- **`plan_objective` passa a salvar.** Quebraria o contrato `{draft}` e os testes da S05 (ADR 0021), e o rascunho sem estado continua útil para quem lista as Tasks sozinho.
- **Uma proposta mutável com lista de eventos.** Contraria o "salva em estado imutável" da sessão e deixaria a versão que o planner escreveu ser reescrita. A cadeia de revisões imutáveis já é a trilha de auditoria.
- **Estimativa em minutos, ou um campo novo em `Task`.** Falsa precisão; e um campo em `Task` mudaria `objectives.json` e ~20 construções de `TaskDraft` para uma informação que nenhum módulo consome.
- **Aprovar chamando `create_objective_as` aninhado.** Abriria uma segunda admissão e um segundo `correlation_id`, e autorizaria `CreateObjective` quando a ação é `ApproveProposal`. O corpo extraído (`create_objective_in`) é o mesmo código com uma só autorização.
- **Agents poderem aprovar.** O ponto da sessão é que texto gerado por agente não inicia trabalho.

## Limites e riscos

- **Janela entre criar o Objective e gravar a aprovação.** O Objective é criado antes de a aprovação ser gravada (dois registros, sem transação). Uma queda nesse intervalo, ou uma escrita que falha, deixa a proposta `pending` com o Objective já criado; a segunda aprovação criaria outro. O erro de escrita nomeia o Objective e manda rejeitar a proposta. Está marcado `shortcut:` em `proposals.rs`. Fechar a janela pede ligar o Objective à proposta (campo novo em `Objective`) ou uma transação entre registros.
- **Modelo `null`.** A sessão do planner não escolhe modelo, então `source.model` é sempre `null` hoje. O campo existe para quando a S13.1 passar a escolher o modelo do planner.
- **Injeção de prompt.** O efeito máximo de um objetivo hostil é uma proposta estranha, que fica `pending` até a pessoa decidir. O planner não tem credencial nem escrita, e nada do texto vira comando: a proposta só tem campos de Task que o `create_objective` já valida. A pessoa ainda lê o `description` de cada Task, que será a instrução do Agent depois de aprovada.
- **Sem execução real do planner.** Como na S05, nenhum teste chama um modelo (D-09). O prompt com `estimate` não foi testado contra o Claude Code.
- **Sem tela.** O operador usa MCP; o desktop só tem os comandos Tauri.
- **Revisões antigas.** As decididas além das 200 mais novas saem do arquivo; a auditoria longa fica no log de fatos.

## Evidência

| Regra | Teste | Onde |
| --- | --- | --- |
| Resposta malformada ou injetada (texto em volta, campo desconhecido, `paths`, Agent, timeout, modelo, permissões, `workspace_isolation`, mais de 256 KiB) | `an_answer_that_is_not_exactly_one_known_object_is_refused`, `a_planner_cannot_choose_where_a_task_writes`, `an_answer_larger_than_the_limit_is_refused_before_it_is_parsed` | `crates/cortex-domain/src/proposal/tests.rs` |
| Ciclo, dependência desconhecida, chave repetida, limite de 10 Tasks | `a_plan_obeys_every_rule_of_creation`, `a_malformed_injected_or_oversized_answer_stores_nothing` | domínio; `crates/cortex-application/src/proposals/tests.rs` |
| Revisão imutável, edição, edição concorrente | `an_edit_supersedes_its_base_and_starts_a_new_pending_revision`, `two_edits_of_the_same_revision_cannot_both_win`, `concurrent_edits_of_one_revision_have_exactly_one_winner` (8 threads) | domínio; aplicação |
| Aprovação duplicada e concorrente | `an_approval_names_the_objective_and_cannot_repeat`, `approving_twice_creates_one_objective_and_names_it`, `concurrent_approvals_create_exactly_one_objective` (8 threads) | domínio; aplicação |
| Rejeição auditável | `a_rejection_decides_for_good_and_keeps_who_when_and_why`, `a_rejection_records_who_when_and_why_and_creates_no_objective` | domínio; aplicação |
| Zero execução antes da aprovação | `a_planner_answer_is_stored_as_a_pending_proposal_with_its_origin_and_creates_no_work`, `nothing_runs_while_a_proposal_is_proposed_edited_or_rejected` (Agent `READY` sem nenhum turno), `only_an_approval_creates_the_objective_with_exactly_the_plans_tasks` (a Task roda só depois) | aplicação |
| Só o usuário decide; saída do planner não vira política | `only_the_user_proposes_edits_rejects_and_approves`, `an_agent_may_read_proposals_but_changes_none`, `the_draft_of_a_plan_carries_no_agent_path_model_timeout_or_estimate`, permissões | aplicação; domínio; `permission.rs` |
| Persistência e arquivo adulterado | `the_proposals_survive_a_reload_and_a_broken_or_newer_file_is_refused`, `a_log_round_trips_and_a_tampered_one_is_caught` | `crates/cortex-infrastructure/src/repositories.rs`; domínio |
| Falha de escrita | `a_proposal_that_cannot_be_written_is_not_created`, `an_approval_that_cannot_be_recorded_names_the_objective_it_created` | aplicação |
| MCP de ponta a ponta (HTTP real, credencial de Agent negada, esquema recusa campo injetado, arquivo em disco) | `a_proposal_creates_nothing_until_the_user_approves_it_and_an_agent_cannot` | `crates/cortex-bootstrap/tests/tasks_mcp.rs` |
| Catálogo, anotações, esquema, documentação | `the_catalog_has_the_fifteen_tools_in_order`, `the_proposal_tools_take_the_ids_and_the_plan_fields_a_planner_may_choose_only`, `the_reference_documents_every_tool_and_every_parameter` | `crates/cortex-mcp/src/tools.rs` |
| Comandos Tauri e DTO | `a_stored_proposal_is_listed_as_the_dto_contract_and_decided_only_by_a_person`, `deciding_or_proposing_with_unknown_ids_and_bad_plans_fails_with_the_cores_codes` | `apps/desktop/src-tauri/src/commands.rs` |

Execuções e resultados: `Planning/baseline.md`, "Execução da sessão 14 da sprint".

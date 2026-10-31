# ADR 0034 — Operação integrada de orquestração: uma verdade, duas superfícies

- **Status:** aceito e implementado (sessão S16 da sprint `Planning/sprint-orquestracao/`, 2026-10-29; issue Linear WIT-17).
- **Data:** 2026-10-29
- **Contexto:** depois das sessões 05 a 15 o Core sabia tudo o que a sprint prometia (DAG, paralelismo, handoff, verificação, supervisão, roteamento, proposta, pausa, retomada, reatribuição), mas o operador só alcançava parte disso. Pausar, retomar e reatribuir não existiam no MCP, nos comandos Tauri nem na tela; cancelar um Objective inteiro não existia no MCP; o DTO da janela estava atrás do JSON do MCP (sem `outputs`, `paths`, `timeout_secs`, `model`, `integration`, e sem `handoff` e `workspace` por tentativa); a janela ignorava os eventos `objective.*`, `task.reassigned`, `handoff.published` e `task.integrated`; não havia como ver o grafo de dependências, só os ids. Havia duas projeções escritas à mão, e nada garantia que continuassem dizendo o mesmo.
  - Fora deste ADR: tela de revisão e edição do DAG de uma proposta (ADR 0031 já a deixou fora), pausa por Task, feed incremental de Objective/Task no MCP, ajuste do prazo de encerramento.
  - Decisão do usuário nesta sessão (AskUserQuestion): a S16 só começou depois de a S15 e a sessão de conversas fecharem, porque as três mexiam nos mesmos arquivos com o build quebrado entre as edições.

## Decisões

### 1. A verdade é a API de aplicação; as superfícies só projetam

Nenhuma regra nasce no MCP nem no Tauri. Cada ação é um caso de uso `*_as(context, …)` da `CortexApi`, que decide permissão, idempotência e erro. As superfícies chamam e mapeiam:

| Ação do operador | API de aplicação | MCP | Comando Tauri | Tela |
| --- | --- | --- | --- | --- |
| Propor e aprovar o plano; **iniciar** | `propose_objective`, `approve_proposal`, `create_objective` | já existiam | já existiam | Orchestrator (instrução) |
| Pausar (`drain` ou `interrupt`) | `pause_objective` | `pause_objective` (novo) | `pause_objective` (novo) | Pause, Interrupt |
| Retomar | `resume_objective` | `resume_objective` (novo) | `resume_objective` (novo) | Resume |
| Cancelar o Objective | `cancel_objective` | `cancel_objective` (novo) | já existia | Cancel |
| Cancelar uma Task | `cancel_task` | já existia | já existia | Cancel (Tasks) |
| Reatribuir | `reassign_task` | `reassign_task` (novo) | `reassign_task` (novo) | Move (Tasks) |
| Resolver Task bloqueada | `approve_task`, `retry_task`, `reassign_task` | já existiam | já existiam | Approve, Retry, Move |

"Iniciar" é a aprovação: um Objective nasce em execução (`approve_proposal`, `create_objective`), e o único jeito de segurá-lo é pausá-lo. Não existe `start_objective`: seria uma segunda porta para o mesmo estado.

### 2. Uma projeção para o que é novo, as mesmas expressões para o resto

- `Flow::shown` (`cortex-domain/src/flow.rs`) é a única forma de mostrar o fluxo de um Objective: `state`, `generation`, `policy`, `reason`, `decided_by`, `changed_at`, sempre os mesmos campos (`null` quando ausentes). O `flow` do MCP e o `flow` do DTO da janela são o mesmo objeto.
- O DTO da janela ganhou o que o MCP já tinha: por Task `outputs`, `paths`, `timeout_secs`, `model`, `integration` e `reassignments`; por tentativa `handoff` e `workspace`. `reassignments` foi também para o MCP. Todos usam as mesmas expressões que `decisions`, `verification` e `model` já usavam (`with_rfc3339_timestamps(serde_json::to_value(...))`), então um campo novo do domínio aparece nos dois do mesmo jeito.
- `waiting.excluded` do MCP passou a trazer sempre `rule` (`null`) e `missing` (`[]`), como a janela sempre trouxe. Foi o teste de paridade (decisão 3) que achou a diferença: o MCP omitia os dois quando vazios.
- `objective.state_conflict` (pausar um Objective cujas Tasks todas acabaram) agora é `state_conflict` no MCP; caía em `invalid_argument` por faltar na tabela de tipos.

### 3. A paridade é um teste, não uma convenção

`the_window_and_the_mcp_tools_show_the_same_objectives_whoever_decided` (`apps/desktop/src-tauri/src/commands.rs`) sobe um Core real com o servidor MCP, cria um Objective de duas Tasks com saídas, caminhos, prazo e dependência, e decide ora pelo MCP (pausar, reatribuir), ora pela janela (retomar, cancelar). Depois de cada decisão compara, **campo a campo e por igualdade do JSON inteiro**, o `list_objectives` da janela com o `list_tasks` do MCP (o único campo só da janela, `conversation_id`, sai da comparação). Confere também que um erro tem o mesmo `code` nos dois lados.

**Limite.** A comparação cobre o Objective e a Task. Uma `Execution` só nasce dentro do domínio, e a arquitetura (`tests/architecture.rs`) impede o crate desktop de depender dele; por isso as tentativas (`routing`, `verification`, `handoff`, `workspace`, `model`) usam as mesmas expressões nas duas projeções, mas não são comparadas campo a campo. Elas são lidas no MCP pelos testes de ponta a ponta com runtime fake e na janela pela execução real (abaixo). `routing` tem, além disso, duas formas com os mesmos fatos: o MCP devolve o registro como está guardado, a janela o achata.

### 4. Eventos: o estado mostrado é sempre uma leitura inteira

- **Janela.** `TasksProvider` mostra sempre o resultado inteiro da última leitura do Core; os eventos só dizem "releia", as leituras não se sobrepõem e uma pedida durante outra vira uma só. Um evento duplicado, tardio, fora de ordem ou perdido não pode corromper nem fazer o estado regredir: no pior caso causa uma leitura a mais. A única brecha real era o intervalo entre a primeira leitura e o fim da assinatura: um evento de antes de alguém ouvir ficava sem reflexo até o próximo. Agora termina-se a assinatura com mais uma leitura. A lista que dispara a leitura ganhou `objective.paused`, `objective.resumed`, `objective.cancelled`, `task.reassigned`, `task.integrated` e `handoff.published`.
- **A geração.** `flow.generation` (ADR 0033) vem no snapshot das duas superfícies. Quem guarda eventos (um cliente MCP, uma tela futura que aplique deltas) descarta o evento de geração menor ou igual à do snapshot que tem; reconectar nunca duplica nem regride.
- **MCP.** Não há feed incremental de Objective/Task (só `poll_agent_events`, de fatos de Agent). O cliente lê `list_tasks` ou `get_task_status`, que são o snapshot inteiro, e compara a geração. Criar um segundo anel com cursor, sem demanda concreta, repetiria a decisão do ADR 0033 de não ter um registro paralelo.

### 5. Telas: o que a pessoa vê e faz, no desenho que já existia

- **Orchestrator.** O Objective ganha Pause (`drain`), Interrupt (pausa e interrompe os turnos) e Resume, ao lado do Cancel; um Objective pausado mostra o que a pausa fez e por quê ("Paused · running turns interrupted · lunch"), e suas Tasks que esperam dizem "The objective is paused". Os botões do Objective ficam parados enquanto uma decisão sobre ele está em voo, e todos são botões nativos (Tab, Enter e espaço). Um Objective em andamento aceita Interrupt; um pausado em `drain` também (aperta a pausa uma vez).
- **Tasks.** O grafo aparece como uma linha sob cada Task de um Objective com mais de uma ("Step 2 · after Setup (COMPLETED) · unblocks Ship (CREATED)"): o passo é 1 mais o maior passo das que ela espera, e Tasks do mesmo passo podem correr lado a lado. Move abre a lista de Agents do projeto e "Any eligible agent" e chama `reassign_task` para a tentativa que a pessoa viu; a recusa do Core aparece acima da tabela e o campo continua aberto. A evidência já existente passou a cobrir a Task concluída: por que concluiu (verificação que passou ou quem aprovou), o que as tentativas entregaram (artefatos, saídas recusadas), o worktree onde rodaram e as decisões e movimentos.
- Estados vazio, carregando e erro são os que a tela já tinha (`Loading tasks…`, `No tasks yet…`, o aviso do erro do Core). Nenhum painel novo.

## Alternativas descartadas

- **Gerar uma projeção da outra** (a DTO a partir do JSON do MCP, ou o inverso). Reescreve as duas superfícies e perde os tipos da janela; o teste de paridade custa menos e já achou uma diferença real.
- **Uma ação `start_objective`.** Duplicaria `approve_proposal` e `create_objective`.
- **Feed incremental no MCP** (`poll_task_events`). Novo anel e cursor, sem consumidor; a geração no snapshot cobre o caso.
- **`expected_generation` nas ações** (o ADR 0033 deixou para esta sessão, "se a UI precisar"). Pausar, retomar e cancelar são idempotentes por construção, e mover já carrega `execution_id`, o "visto" da pessoa; nenhuma tela precisou.
- **Aplicar na tela a resposta de cada ação.** Duplicaria a leitura que o evento já dispara e abriria a janela a mostrar um estado mais velho que o do Core.
- **Resumo e contagens no `ObjectiveView`.** Deriváveis das Tasks; o `status` do Objective já é o resumo.

## Limites e riscos

- **Paridade só até a Task** (decisão 3). Um campo novo de tentativa que alguém projete só de um lado não seria pego pelo teste automático.
- **`routing` em duas formas**, com os mesmos fatos.
- **Sem feed incremental no MCP.** Um cliente que queira reagir sem pesquisar precisa de um.
- **O grafo é uma linha de texto**, não um desenho. Cobre ler a ordem, o paralelismo e quem espera por quem; não cobre uma visão espacial de um plano grande.
- **A tela não cria Objectives com várias Tasks, saídas ou caminhos** (só o MCP). Acompanha-os e os controla.
- **A pausa por Objective e o prazo de 30 s** continuam como no ADR 0033.
- **A tela de revisão e edição do DAG de uma proposta** continua fora (ADR 0031); propor e aprovar são pelo MCP.

## Evidência

Ver "Execução da sessão 16 da sprint" em `Planning/baseline.md` (comandos, contagens e mutações) e `Planning/sprint-orquestracao/SPRINT.md` (registro da sprint e execução real).

| Regra | Teste | Onde |
| --- | --- | --- |
| O fluxo é mostrado com os mesmos campos em qualquer estado | `a_flow_is_shown_with_the_same_fields_whatever_its_state` | `crates/cortex-domain/src/flow.rs` |
| As quatro tools novas existem, são de controle e fecham o schema | `the_catalog_has_the_fifteen_tools_in_order`, `the_annotations_follow_the_class_of_the_tool`, `every_schema_is_a_closed_object`, `the_flow_tools_take_ids_a_policy_and_a_note_only`, `the_reference_documents_every_tool_and_every_parameter` | `crates/cortex-mcp/src/tools.rs` |
| Janela e MCP mostram o mesmo Objective, quem quer que decida | `the_window_and_the_mcp_tools_show_the_same_objectives_whoever_decided` | `apps/desktop/src-tauri/src/commands.rs` |
| Os comandos de fluxo devolvem o contrato do DTO e repetem sem mudar | `the_flow_commands_return_the_objective_and_the_task_as_the_dto_contract` | `apps/desktop/src-tauri/src/commands.rs` |
| Fan-out em paralelo, pausa que interrompe, retomada na tentativa seguinte, evidência de toda Task, conclusão | `an_operator_follows_a_fan_out_in_parallel_pauses_and_resumes_it_and_reaches_the_evidence` | `crates/cortex-bootstrap/tests/tasks_mcp.rs` |
| Falha, reatribuição, retentativa e aprovação por uma pessoa | `a_failed_check_is_recovered_by_moving_the_task_and_a_person_deciding_through_the_tools` | `crates/cortex-bootstrap/tests/tasks_mcp.rs` |
| Cancelar o Objective acaba tudo, é uma decisão, e agente nenhum decide | `cancelling_an_objective_through_the_tools_ends_every_task_and_agents_cannot_decide` | `crates/cortex-bootstrap/tests/tasks_mcp.rs` |
| Recuperação depois de uma queda, com pausa e movimento | `a_pause_and_a_move_survive_a_crash_and_nothing_starts_until_the_resume` (S15) | `crates/cortex-bootstrap/tests/orchestration.rs` |
| Pausar, retomar, interromper, teclado, ação em voo, recusa do Core, ação feita em outro lugar, eventos repetidos ou fora de ordem, evento anterior à assinatura | os oito testes de "Orchestrator panel: pause and resume" | `apps/desktop/ui/src/test/operation.test.tsx` |
| Grafo, paralelismo, evidência, worktree, mover (para um Agent e para nenhum), recusa e fechar | os oito testes de "Tasks screen: the graph, the evidence and the move" | `apps/desktop/ui/src/test/operation.test.tsx` |
| Os comandos novos chamam o IPC com os nomes e argumentos do contrato | `tauriClient.test.ts` | `apps/desktop/ui/src/test/tauriClient.test.ts` |

### Execução real

Execuções 3 a 6 de D-09 (`Planning/wp06-run.md`, "Operação integrada (S16)"), no app real, com a tela lida e clicada por CDP: com o Claude Code, um Objective de quatro Tasks (uma, duas lado a lado, uma que espera as duas) completou em 16,5 s com evidência de verificação em todas; a pausa feita na tela durante as duas em paralelo segurou a última, que disse por que esperava, e a retomada a deixou correr; uma interrupção feita na tela chegou a `PAUSED` em 0,7 s com a tentativa `CANCELLED` pela causa `objective.paused` e sem retry gasto, e o cancelamento seguinte acabou a Task. O OpenCode não pôde rodar por limite do provedor. O clique foi disparado por script; o planner real, o movimento de uma Task e a recuperação de uma queda com runtime real não foram exercitados.

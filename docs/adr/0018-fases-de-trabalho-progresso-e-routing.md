# ADR 0018 — Fases de trabalho, progresso do plano e Router auditável

- **Status:** aceito (Sessão 12)
- **Data:** 2026-10-18
- **Contexto:** o prompt "Sessão 12: Work Phases & Progress" pede que o card do Agent mostre o que ele está fazendo (fase e progresso) a partir de dados reais. O TODO da época chamava de S12 o Routing (TODO 12.1–12.5; Plan §22, §5.6). Perguntado, o usuário pediu as duas coisas nesta sessão: o Routing do TODO e as fases/progresso do prompt. A lista de fases do prompt não existia no `Plan.md`; os nomes em português do prompt ficam aqui como nomes canônicos.
- **Nota:** durante a sessão, `Planning/Plan.md` e `Planning/TODO.md` foram reescritos fora dela (estágios A–F e pacotes WP-01…WP-09, com "S12 Routing" como candidato do Stage F). Esta sessão não editou esses arquivos; o registro fica neste ADR (ver "Registro no planejamento").

## Decisões (confirmadas com o usuário)

1. **Rótulos em inglês** no card, como o resto da interface; os nomes em português são os canônicos (tabela abaixo), mapeados 1:1.
2. **Só evidência.** Os adapters normalizam o que a CLI relata (chamadas de ferramenta, plano, permissão negada) num fato neutro; um único classificador no Core decide a fase por uma tabela fixa. Fase sem sinal real ("Definindo escopo", "Revisando", "Aguardando aprovação") existe no modelo tipado e no mapeamento de rótulos, mas não tem produtor até existir um sinal. Sem LLM, sem heurística por volume de saída, sem instrução extra para a CLI.
3. **Progresso = plano do próprio runtime:** passos concluídos / total do último plano que o runtime escreveu no turno (Claude Code `TodoWrite`, Codex `todo_list`, ACP `plan`). Sem plano, progresso desconhecido (`step —`). Recomeça a cada turno e some com o fim da Session. Só em memória.
4. **Routing do TODO S12** sobre o dispatcher da S8 e os behaviors da S11.

## Fases de trabalho

`cortex_domain::work`. A fase é separada do lifecycle (Plan §9.2): o Agent continua `READY`/`BUSY`; a fase descreve o turno em andamento. O dono é o `SessionRegistry`, que já é dono dos turnos (`begin_turn`/`record_turn`), com um `WorkTracker` por Agent ao lado do buffer de saída.

| Canônico (pt) | id estável | Rótulo (UI) | Evidência que produz |
| --- | --- | --- | --- |
| — | `unclassified` | Working | Turno começou e nada classificável foi relatado; ferramenta sem fase (subagente, MCP, desconhecida) |
| Definindo escopo | `scoping` | Scoping | Sem produtor |
| Planejando | `planning` | Planning | Ferramenta de plano (`ExitPlanMode`), ou plano escrito antes de qualquer outra ferramenta do turno |
| Pesquisando | `researching` | Researching | Ler, buscar, web |
| Escrevendo código | `writing_code` | Writing code | Editar, escrever, mover ou apagar arquivo |
| Executando comandos | `running_commands` | Running commands | Comando de shell |
| Executando testes | `running_tests` | Running tests | Comando de shell que roda um test runner conhecido |
| Revisando | `reviewing` | Reviewing | Sem produtor |
| Corrigindo | `fixing` | Fixing | Edição depois de um test run que falhou no mesmo turno, até um test run passar |
| Aguardando aprovação | `awaiting_approval` | Awaiting approval | Sem produtor até o Permission System (V2): os adapters negam todo pedido em vez de esperar |
| Finalizado | `finished` | Done | O turno terminou com sucesso (contrato de conclusão do runtime) |
| Bloqueado | `blocked` | Blocked | Uma permissão que o runtime pediu foi negada; vale até a próxima atividade |

- **Turno** (`WorkTurn`): `idle`, `running`, `completed`, `interrupted`, `failed`. Turno que falha ou é interrompido termina **sem fase** (o card mostra "Turn failed"/"Interrupted"); o progresso fica como o runtime deixou. Nada marca 100%: um plano com todos os passos concluídos não conclui a Task.
- **Transições:** o fim do turno é final para ele (atividade atrasada não muda nada); um input enfileirado não reinicia o turno em andamento e começa um novo quando ele termina; um `send` que falha devolve o estado anterior (`turn_not_started`); o fim da Session (stop, crash, liberação por ociosidade) limpa tudo. Modo terminal não relata atividade: sem fase.
- **Test runners** (`is_test_command`): `cargo test|t|nextest`, `npm|pnpm test`, `npm|pnpm|yarn|bun run test*`, `yarn test*`, `bun|deno|go|dotnet|swift|mix test`, `mvn test|verify`, `gradle(w) test|check`, `make test|check`, `playwright test`, `pytest`, `python -m pytest|unittest`, `vitest`, `jest`, `mocha`, `ava`, `rspec`, `phpunit`, `ctest`, `tox`, `nox`, `Invoke-Pester`; através de `npx`/`bunx`/`time`/`cross-env`, `uv|poetry|pipenv|hatch run`, `bundle|pnpm|yarn|bun <sub> <test runner>`, variáveis `A=b`, partes de comando composto (`;`, `&&`, `|`) e a string que um shell recebe (`powershell -Command '…'`, `pwsh`, `cmd /c`, `bash -lc`, até 3 níveis). O texto do comando só é lido pelo classificador: não vai em evento nem log.

## Eventos

- `agent.phase_changed` e `agent.progress_changed` (catálogo em `event_types`), publicados pelo Outbox do `SessionRegistry` depois do lock, com o `correlation_id` do turno (o do `send` ou do despacho da Task). Payload: `agent_id`, `session_id`, `runtime_id`, `execution_id`/`task_id` quando o turno é de uma Task, `from`, `to`, `reason` (`turn_started`, `tool_execute_tests`, `tool_edit_after_failed_tests`, `plan_updated`, `permission_denied`, `turn_completed`, `session_ended`, …), `revision`, e o snapshot inteiro (`turn`, `phase`, `progress`).
- **Ordem e duplicata:** `revision` cresce 1 por mudança e nunca volta enquanto o Core roda (atravessa Sessions). Mudança nula não publica nada. Um fato muda as duas coisas com a mesma `revision` (dois eventos). A janela aplica o snapshot de qualquer um dos dois e guarda o de maior `revision`, então evento atrasado ou repetido não sobrescreve estado novo.
- **Fora do feed MCP.** `poll_agent_events` (256 eventos) não recebe esses eventos, para não empurrar os de lifecycle para fora; o MCP lê a fase em todo snapshot de Agent (`work`).

## Adapters

- **Claude Code:** blocos `tool_use` (Read/Grep/Glob/WebFetch/Edit/Write/Bash/PowerShell/ExitPlanMode → tipo; `TodoWrite` → plano), `tool_result.is_error` → fim, e a mensagem estruturada `system`/`permission_denied` → bloqueado. Conferido contra o Claude Code 2.1.301 (haiku): `tool_use`, `tool_result` e a negação. `TodoWrite` não foi oferecido em `-p` nessa versão, então o formato de `todos` não foi visto ao vivo.
- **Codex:** `command_execution` (início, fim por `status` e `exit_code`), `file_change`, `web_search`, `mcp_tool_call`, `todo_list`. Conferido contra o codex-cli instalado: `command_execution`. No Windows o comando vem embrulhado em `powershell.exe -Command '…'`, por isso o classificador lê a string do shell.
- **OpenCode (ACP):** `tool_call` (por `kind`), `tool_call_update` (fim por `status`), `plan`, e a negação que o próprio adapter faz em `session/request_permission`. O OpenCode 2 anuncia a chamada de shell `pending` com `rawInput: {}` e manda o comando num `tool_call_update` posterior: o adapter relata o início de novo, uma vez, com o comando.

## Routing (TODO S12)

`cortex_domain::routing::decide` é uma função pura: não conhece Process Manager, Session, Resource Manager nem threads (teste de arquitetura no próprio módulo). Ela devolve `Route { mode, considered, excluded[{code, message, rule?}], selected, fallbacks, rule_applied, reasons }`; quem age é o dispatcher.

1. **Candidatos:** os Agents do projeto da Task (e o atribuído, onde estiver).
2. **Filtros duros, em ordem:** modo manual (só o atribuído) → modo estruturado → runtime registrado → runtime não relatado indisponível pela última checagem de saúde (`RuntimeHealthBoard`, nunca uma checagem nova) → capabilities exigidas (`turn_completion` + requisitos) → regras `allow`/`deny` (a primeira que casa por prioridade decide; nenhuma casa = permitido) → Agent `READY` e livre → não tomado por outra Task na mesma rodada.
3. **Ordenação determinística:** depois de tentativa falha, os Agents ainda não tentados primeiro, e entre eles os fallbacks configurados do runtime que falhou, na ordem; depois, por modo: `policy` pela primeira regra `prefer` que casa e então o runtime preferido do behavior (S11); `auto` pelo runtime preferido e então o runtime menos carregado (Agents `BUSY` nele); por fim a ordem de criação. Sem aleatoriedade.
- **Modos:** `auto` (padrão), `policy`, `manual`. Task com Agent atribuído é sempre `manual`: valida e explica se for impossível, nunca escolhe outro, sem fallback. `manual` configurado não roteia Task sem Agent atribuído.
- **Configuração:** no `routing` dos behaviors (ADR 0016), escopo global ou de projeto, precedência campo a campo: `mode`, `rules` (`id`, `effect` `allow|deny|prefer`, `priority` 0–1000, `runtime?`, `agent?`, `task_types?`; até 64; `prefer` precisa de `runtime` ou `agent`), `fallbacks` (`{runtime: [runtimes]}`), além do `prefer_runtime` da S11. Lista de fallbacks com ciclo (inclusive `a → a`), runtime repetido ou vazia invalida a entrada, que é registrada e não vale.
- **Auditoria:** a decisão que inicia uma tentativa é gravada nela (`Attempt.routing`, campo aditivo em `objectives.json`, `schema_version` inalterado), com `decision_id` = `routing_decision_ref`, e publicada como `routing.decision` logo antes do `task.started`, que carrega `routing_decision_ref`. Nenhum custo é afirmado. Uma Task sem rota não grava decisão a cada rodada: o motivo de espera é a explicação do mesmo Router (`waiting.not_routable` para regra `deny`, runtime indisponível ou modo manual sem Agent; os motivos da S8 continuam para os demais casos).
- **Superfícies:** desktop (`AttemptDto.routing`, tela Tasks; tela Behaviours mostra `routing.mode/rules/fallbacks`), MCP (`routing` em cada tentativa de `get_task_status`/`list_tasks`).

## Desvios do Plan §22 (registrados, não corrigidos no Plan)

- **"Cada candidato só é tentado uma vez por task":** o retry prefere quem não foi tentado, mas, sem outro Agent elegível, volta ao que falhou (o comportamento da S8, que o `max_retries` limita). Excluir de vez deixaria a Task de um Agent só sem retry.
- **Complexidade/risco, histórico e custo:** a Task não tem esses dados e nenhum runtime relata custo; não entram na heurística. **Desempate por LLM:** fora (S22). **Capability Registry `confirmed/degraded`:** fora; vale o `declared`.

## Validação

- Domínio 236 (novos: `work`, `session::work`, `routing`, behaviors de routing), aplicação 220 (fase pelo `send` real até o stop, decisão gravada e publicada antes do `task.started`, regra `deny` com motivo, retry no fallback configurado, Agent vivo roteado apesar de checagem de saúde antiga), infraestrutura 117 (decisão gravada e relida de `objectives.json`), MCP 68, adapters 48/47/56, host 44 (contrato JSON de `work` e da decisão), composition root (todos os testes de integração, menos `codex`, que o antivírus põe em quarentena), UI 493 (Vitest), `tsc` e `vite build`. `cargo clippy --workspace --all-targets -D warnings` limpo; `cargo fmt --check` limpo nos arquivos desta sessão (as diferenças restantes já estavam no HEAD: `runtimes.rs`, `setup.rs` e os imports dos adapters).
- **E2E na janela real** (Claude Code 2.1.301, haiku, data dir isolado, CDP): turno manual "ler `notes.txt` e rodar `npm test`" publicou `unclassified → researching (tool_read) → running_tests (tool_execute_tests) → blocked (permission_denied) → finished (turn_completed)`, revisões 1–5, e o card mostrou cada uma; a resposta citou o número do arquivo e a negação. Stop → fase "—". Uma Task despachada pelo Router concluiu com a decisão (`auto`, Agent selecionado, motivos) gravada na tentativa, `routing_decision_ref` no `task.started` e visível na tela Tasks. Fechamento com `core.stopped`, sem filho vivo, `processes.json` vazio; o log não tem o texto do comando nem chave.
- **Revisão adversarial** (núcleo e superfícies): nenhum achado alto; 4 médios e 3 baixos, todos corrigidos com teste. Saúde antiga não exclui mais Agent vivo, e `runtime.health_changed` acorda o dispatcher. Um turno não enviado devolve também os ids do turno anterior, e o fim da Session sempre os limpa. Um test run negado não conta como teste que falhou: `PermissionDenied` leva o id da chamada, e `declined` do Codex não é resultado. O contrato JSON do host foi atualizado. Outras correções: o marcador do `<summary>`, o `aria-colspan` e o texto da tool MCP.

## Limitações

- Três fases sem produtor (decisão 2). "Bloqueado" só aparece quando o runtime relata a negação de forma estruturada.
- O progresso depende de o runtime escrever um plano; muitos turnos curtos não escrevem.
- Fase e progresso não são persistidos: depois de um restart do Cortex não há turno vivo, então não há fase.
- O Router não vê a saúde de um runtime nunca checado (`unknown` passa) e decide sobre o `declared` de capabilities.

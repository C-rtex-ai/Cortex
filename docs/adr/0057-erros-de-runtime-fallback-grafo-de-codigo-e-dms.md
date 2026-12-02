# ADR 0057 — Erros de runtime classificados, fallback de modelo, grafo de código (Graphify) e conversas entre agents

- **Status:** aceito (WIT-58, MAJOR UPDATE P0+P1)
- **Data:** 2026-12-01
- **Contexto:** o prompt "CORTEX — MAJOR ENGINEERING UPDATE" pediu oito frentes. O usuário escolheu P0 + P1 para esta sessão: gate de plano, erros imediatos, fallback de modelo, Graphify, DMs entre agents, indicador de atividade e mensagens em blocos. Ponytail e Obscura (P2) ficaram para outra sessão. Boa parte já existia: o gate `orchestrator.plan_first` (ADR 0055), o retry com backoff (ADR 0028), a escolha de modelo por tentativa (ADR 0030), o ranking do Router que prefere Agents não tentados (ADR 0029), o `Recipient::Coordinator` (WIT-55) e o espelho das mensagens entre agents no grupo (WIT-47).

## Decisões

1. **Gate de plano também no `start_agent`.** Um Orchestrator só cria *ou inicia* um worker enquanto alguma task do projeto espera (`CREATED`/`READY`) num plano gravado. O gate lê o repositório de Objectives, nunca o que o chamador diz; `create_objective` relê o Objective gravado e recusa com `objective.not_persisted` se as tasks não voltarem. A pessoa (desktop) continua criando agents livremente.
2. **Classificação no próprio fato do turno.** `runtime_error::classify` lê só o texto do runtime (sem chute): `rate_limited` (429), `usage_limit` (quota, billing, "usage limit"), `context_window` (413, "prompt is too long"), `authentication` (401/403, "/login"), `provider_unavailable` (5xx, 529, overloaded), `timeout`, `connection`, `agent_internal` (processo saiu sem resultado), `interrupted`, `unknown`. `session.turn_failed` ganha `error_kind`, `retryable`, `http_status` e `provider_code`. Falhas não classificadas mantêm os códigos antigos (`runtime.turn_runtime_error`, `runtime.turn_process_exited`).
3. **Comunicação imediata, sem polling.** Cada turno que falha publica `agent.error_reported` (agente, runtime, provedor quando a CLI fala com um só, modelo, Task, HTTP, código do provedor, mensagem, momento, retry possível e o que o Core faz em seguida) e, se o projeto tem um coordenador (Agent com papel Orchestrator) que não é o próprio agente, um aviso `Sender::Core` na caixa dele. A janela mostra o fato em Events como problema; o texto do runtime não é guardado ali.
4. **Fallback decidido pelo Core, puro e recuperável.** `runtime_error::plan` decide a partir das Executions da Task (cada uma grava runtime, modelo e causa), então um restart recupera o estado e um modelo que falhou nunca volta na mesma Task:
   - limite, quota, janela de contexto ou provedor fora: **outro modelo do mesmo runtime** (a lista `Fixed` que o adapter declara), no mesmo Agent e na mesma Session (`ModelSource::Failover`, Router `routing.fallback_model`);
   - sem modelo sobrando, ou credencial recusada: **um Agent de outro runtime**; o runtime esgotado entra em `Task.fallback.avoid_runtimes` e o Router o exclui (`routing.fallback_avoided`). Autenticação nunca é repetida no mesmo runtime;
   - sem alternativa, ou passado `MAX_FALLBACKS` (3): a Task falha com `task.no_fallback` ou `task.fallbacks_exhausted`, com a mensagem do runtime e o que fazer.
   Fallbacks não consomem o `max_retries` da Task e não esperam backoff. A próxima tentativa recebe uma nota com o que a anterior parou e o lembrete de que o que ela mudou continua na pasta. Uma decisão da pessoa (retry, reassign) limpa o fallback.
5. **Graphify como porta.** `CodeGraphPort` no domínio, `GraphifyCli` na infraestrutura (`graphify update <root>`, `graphify query|explain|affected --graph`), tudo pelo `CommandPort` (sem shell, árvore encerrada em timeout ou cancelamento). A aplicação mantém **uma fila, uma thread, um projeto por vez**: pedidos esperam um debounce de 3 s (vários fins de trabalho viram um update), um pedido durante o update roda uma vez depois dele. Gatilhos: uma task termina e seu Objective fica final, ou uma Session de Agent fecha/se perde; a pessoa pode pedir "Update now". O status fica ao lado do grafo (`graphify-out/cortex-status.json`); no drain o update em curso é cancelado e gravado `queued`, retomado no próximo start. Update falho mantém o grafo anterior respondendo.
6. **O grafo como contexto compartilhado.** Ferramentas MCP de leitura `graph_status`, `graph_query`, `graph_explain`, `graph_affected` (Action `query_code_graph`; agent sempre no próprio projeto). O planner recebe a resposta do grafo para o objetivo no pacote de contexto (ADR 0055); o texto do Orchestrator manda consultar o grafo antes de planejar.
7. **Conversas entre dois agents.** `list_agent_conversations` / `read_agent_conversation` leem o log do bus (fonte completa, com tópico, Task e estado), em ordem de sequência; a página Chats ganha "Between agents" e atualiza com `message.sent`/`acked`/`expired`. Nada é escrito ao ler.
8. **Chat.** Indicador de atividade por fase do runtime (digitando, pensando, executando ferramentas, aguardando resposta) com avatar e nome; respostas longas divididas só entre blocos Markdown de topo (código, listas e tabelas nunca são cortados); tom fixo por agent na borda do balão; orquestrador com selo e fundo próprios.

## Alternativas recusadas

- **Retentar o mesmo modelo após 429:** gasta a janela do limite e atrasa o trabalho; o pedido foi trocar de modelo.
- **Guardar o estado de fallback num campo novo além da Task:** as Executions já têm runtime, modelo e causa; derivar evita esquema novo e sobrevive a restart.
- **Rodar Graphify a cada turno:** CPU constante num projeto grande; o usuário escolheu fim de Objective ou de Session.
- **Novo adapter de log para DMs:** o bus já é a fonte; o espelho no grupo só cobre o que veio depois do WIT-47.

## Revisão de 2026-12-02: o teste real

O usuário rodou uma tarefa real (orquestrador Kilo com modelo gratuito, worker Claude Code). Quatro defeitos, corrigidos:

1. **Limite da conta tratado como limite do modelo.** "You've hit your 5-hour limit" vale para todos os modelos da conta; o fallback trocou sonnet → opus → haiku → fable no mesmo limite. Agora `usage_limit` vai direto para outro runtime (`Recovery::OtherRuntime`), como a credencial recusada.
2. **Modelo indisponível não reconhecido.** "Fable 5.2 requires usage credits. Switch to another model" caía em `unknown` e era repetido pela política de retry (o "insistiu no modelo"). Novo tipo `model_unavailable` (créditos, modelo inexistente, fora do plano): troca de modelo e o modelo nunca volta na Task.
3. **Sem alternativa, a Task falhava e o orquestrador replanejava o mesmo plano.** Agora, sem Agent de outro runtime, a Task fica `READY` com o runtime evitado (`Plan::OtherRuntime { waiting: true }`, recovery `await_runtime`) e o aviso ao coordenador diz para criar um worker em outro runtime e não criar outro Objective. O `plan_first` deixa criá-lo, porque a Task espera. A guarda de laço (`task.fallbacks_exhausted`) continua.
4. **O orquestrador criou uma task e um agent só para "inspecionar o projeto e ler as skills".** Pesquisar é dele: Claude Code ganha `--tools Read,Glob,Grep,WebSearch,WebFetch`, Kilo `read/glob/grep/list/webfetch` (edit e bash negados), `orchestrator_answer` permite leitura dentro do projeto (nunca segredos nem fora dele) e web, o texto do papel manda pesquisar sozinho, e `create_objective` de um orquestrador recusa task `analysis` (`orchestrator.research_yourself`). Cursor e Antigravity continuam sem leitura (rodam numa pasta da sessão, fora do projeto): pesquisam pelo grafo.

Também: a primeira pergunta ao grafo de um projeto sem grafo (e o planner) inicia o build em segundo plano; a lista de conversas entre agents omite agents removidos.

## Limites conhecidos

- A classificação depende do texto que cada CLI escreve; um formato novo cai em `unknown` e segue a política de retry.
- Fallback de modelo só existe para runtimes com `model_switching` e lista `Fixed` (hoje Claude Code); os outros vão direto para outro runtime.
- O `graphify update` sem `--force` recusa um grafo menor; após apagar muito código o status fica `failed` com a mensagem do Graphify até um update forçado.
- Graphify não é instalado pelo Cortex: o status `tool_missing` mostra `uv tool install graphifyy`.

## Evidência

- Domínio: `runtime_error/tests.rs` (classificação de 12 mensagens, códigos, troca de modelo, outro runtime, credencial, guarda de laço, nota), `code_graph.rs`, `model_routing.rs` (failover antes do modelo da Task).
- Aplicação: `model_routing/tests.rs` (429 no dispatcher real: sonnet → opus → haiku na mesma Session, depois outro runtime; 3 avisos ao coordenador; credencial sem alternativa falha uma vez), `agent.rs` (start antes do plano recusado), `code_graph/tests.rs` (7: fim de Objective, burst, nunca dois ao mesmo tempo, falha mantém grafo, ferramenta ausente, drain e retomada, escopo do agent), `conversations.rs`.
- Infraestrutura: `code_graph.rs` contra o Graphify real (update incremental, query, affected, nó inexistente, status).
- UI: `events.test.tsx`, `projects.test.tsx` (seção Code graph), `agentConversation.test.tsx`.

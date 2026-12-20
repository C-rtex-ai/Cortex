# Architecture Decision Records

Decisões de arquitetura do Cortex, em ordem. O status e o contexto de
cada decisão estão no cabeçalho do próprio arquivo; este índice é só
o mapa. Ao adicionar um ADR, acrescente a linha dele aqui.

Nota: existem dois ADR 0035 (colaboração nativa e papel de
orquestrador), numerados em paralelo; a renumeração é decisão
pendente do mantenedor, então os dois seguem listados como estão.

| ADR | Decisão |
| --- | --- |
| 0001 | [Fundação técnica do Cortex](0001-fundacao-tecnica.md) |
| 0002 | [Projects, Agents e Event Bus mínimo](0002-agentes-projetos-e-event-bus.md) |
| 0003 | [Primeiro runtime real: Claude Code](0003-primeiro-runtime-claude-code.md) |
| 0004 | [Interface de Agents (UI inicial)](0004-interface-de-agents.md) |
| 0005 | [Controle básico: ciclo de vida idempotente, limite de processos, shutdown, recovery e contrato de runtime](0005-controle-basico.md) |
| 0006 | [Terminal interativo real nos Agent Cards: modo por Agent, ConPTY no Process Manager e contrato aditivo de runtime](0006-terminal-interativo.md) |
| 0007 | [Landing page pública: projeto estático separado em `apps/landing`](0007-landing-page.md) |
| 0008 | [MCP server: Streamable HTTP local hospedado pelo composition root, caller autenticado no Core e gate de permissão básico](0008-mcp-server.md) |
| 0009 | [Runtime adapters: contrato v2, Codex por turno, OpenCode via ACP, health não bloqueante e interrupt](0009-runtime-adapters.md) |
| 0010 | [Acesso remoto ao MCP: OAuth 2.1 no Cortex, aprovação na janela e host público configurado](0010-mcp-acesso-remoto-oauth.md) |
| 0011 | [Orquestração básica: Objective, Task com tentativas, Agent BUSY e dispatcher determinístico](0011-orquestracao-basica.md) |
| 0012 | [Janela sem moldura no Windows e primeiro instalador (0.1.0)](0012-janela-sem-moldura-e-instalador.md) |
| 0013 | [Site de documentação estático em `apps/docs`](0013-site-de-documentacao.md) |
| 0014 | [Skills globais: pastas com manifesto, aprovação explícita e entrega por referência](0014-skills-globais.md) |
| 0015 | [Instalador 0.2.0, configuração dos CLIs de agentes na primeira execução e download do beta](0015-instalador-beta-e-configuracao-de-agentes.md) |
| 0016 | [Hooks e behaviors: políticas tipadas lidas no boot, execução isolada e liberação por ociosidade](0016-hooks-e-behaviors.md) |
| 0017 | [Troca de workspace: o Core reinicia em outro diretório de dados, e cada um guarda seus Agents](0017-troca-de-workspace.md) |
| 0018 | [Fases de trabalho, progresso do plano e Router auditável](0018-fases-de-trabalho-progresso-e-routing.md) |
| 0019 | [Cortex contido em um Job Object e limpeza de gravações parciais no boot](0019-cortex-contido-em-job-object.md) |
| 0020 | [Verificação de conclusão por evidência](0020-verificacao-por-evidencia.md) |
| 0021 | [Planner por LLM com rascunho validado (F14)](0021-planner-por-llm.md) |
| 0022 | [Execution como entidade própria](0022-execution-como-entidade.md) |
| 0023 | [Scheduler do grafo de Tasks](0023-scheduler-do-grafo-de-tasks.md) |
| 0024 | [Reservas de despacho concorrente](0024-reservas-de-despacho-concorrente.md) |
| 0025 | [Message Bus de agentes](0025-message-bus-de-agentes.md) |
| 0026 | [Contexto e handoff de artefatos entre Tasks](0026-handoff-de-artefatos.md) |
| 0027 | [Worktrees e leases de paths para Tasks concorrentes](0027-worktrees-e-leases-de-paths.md) |
| 0028 | [Supervisor de execução: prazo, heartbeat, retry com jitter e fencing](0028-supervisor-de-execucao.md) |
| 0029 | [Roteamento por requisito, capacidade e carga](0029-roteamento-por-requisito-capacidade-e-carga.md) |
| 0030 | [Roteador de modelo KEV-4B, Decisões Automáticas e Settings](0030-roteador-de-modelo-decisoes-automaticas-e-settings.md) |
| 0031 | [Planner com proposta de plano aprovada pelo usuário](0031-proposta-de-plano-aprovada-pelo-usuario.md) |
| 0032 | [Tasks em Agents de terminal: o fim do turno é o silêncio do terminal](0032-tasks-em-agents-de-terminal-por-periodo-de-silencio.md) |
| 0033 | [Controles de fluxo do Objective: pausa, retomada, cancelamento com prazo e reatribuição](0033-controles-de-fluxo-do-objective.md) |
| 0034 | [Operação integrada de orquestração: uma verdade, duas superfícies](0034-operacao-integrada-de-orquestracao.md) |
| 0035 | [Colaboração nativa entre agents: um interruptor, um comando, o barramento que já existia](0035-colaboracao-nativa-entre-agents.md) |
| 0035 | [Papel de orquestrador e pausa de Agent](0035-papel-orquestrador-e-pausa-de-agent.md) |

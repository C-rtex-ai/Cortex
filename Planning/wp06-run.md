# WP-06 — Primeiro turno real com Claude Code

Registro de uma execução real (D-09: 1 de 10). Uma Task, uma Execution, sem retry.

## Identificação

| Campo | Valor |
| --- | --- |
| Data | 2026-10-19 |
| Cortex HEAD | `f702d27c635dfdd339818b997aac3a90f8b48ede` (branch `feat/s12-fases-e-routing`, árvore limpa) |
| Binário | `target\debug\cortex-desktop.exe`, build do HEAD acima (`npm ci && npm run build`, `cargo build -p cortex-desktop`; ambos sem erro) |
| claude | 2.1.301 (Claude Code) |
| Sandbox | `C:\Users\artur\Projects\cortex-wp06-sandbox`, commit baseline `ddc8bfd286e7e6b6f8dfc00517556c139ab2c1c2` |
| Runtime / modelo / esforço | Claude Code, interação estruturada. Modelo: "Default" na criação do agente; a tela de detalhes do agente mostra `model —`. Esforço: não exposto pelo Cortex. |
| Teto de custo | US$ 1,00 por execução (definido pelo usuário) |

## Estados e tempos

| Item | Valor |
| --- | --- |
| Task | CREATED → RUNNING → COMPLETED |
| Execution `01a1559c-34ab-7438-8161-5155cfc5fc13` | attempt 1, outcome COMPLETED, `failure_class` nulo |
| Início | 2026-10-19T19:21:02.897Z (16:21:02 -03:00) |
| Fim | 2026-10-19T19:21:22.272Z |
| Duração | 19,4 s |
| Custo estimado | **não disponível.** O Cortex não mostra custo nem tokens (a tela de Stats do agente não tem o campo) e o log não o registra. A execução foi de uma única volta curta sem nenhuma escrita; o teto de US$ 1,00 não foi atingido, mas isso não foi medido. |
| Retries | nenhum (a política padrão, `max_retries: 1`, não foi acionada porque a tentativa terminou como COMPLETED) |

## Intervenções manuais (horário -03:00, aproximado)

Preparação, antes da Task:

1. ~16:15 e ~16:16: abri duas instâncias extras do Cortex (instalada e debug) ao procurar a janela. As duas falharam com `instance.already_running` e não tocaram em nenhum dado.
2. ~16:18: fechei a instância principal pelo X. Fechei a duplicada travada (janela em branco, pid 8988) com `CloseMainWindow`.
3. ~16:19: cadastrei o sandbox em `%LOCALAPPDATA%\Cortex\projects.json` (backup em `projects.json.wp06.bak`). A interface do Cortex não tem como adicionar um projeto, e o único projeto existente era o próprio repositório do Cortex. Edição feita com o Cortex fechado.
4. 16:19:46: reabri o build debug (pid 27544).

Durante a Task:

5. ~16:20: Agents → New agent: nome `wp06-claude`, projeto "WP-06 sandbox", runtime Claude Code, interação Structured, modelo Default.
6. ~16:20: Console → Start (agente READY).
7. 16:21:02: Orchestrator → digitei a instrução da Task e cliquei Send.
8. 16:21:47: fechei o Cortex pelo X.

Nenhuma intervenção durante a execução (sem cancelar, sem reenviar). Total: 4 ações na Task (passos 5–8) mais a preparação 1–4.

Observação: o Cortex não tem objetivo "apontando para um repositório" nem cadastro de projeto pela interface. O fluxo real é projeto (registrado fora do app) → agente → instrução no Orchestrator, que cria um Objective com uma Task. O título do Objective é o texto da instrução, não "WP-06 sandbox".

## Verificação no sandbox

- `npm test` antes: falha, exit 1 (`'ação-rápida'` ≠ `'acao-rapida'`).
- `npm test` depois (16:21:29): **falha, exit 1**, mesma saída.
- `git status --short` e `git diff`: vazios. Nenhum arquivo foi alterado.
- `git diff --stat -- test/`: vazio.

## Processos órfãos

- Após a Task (agente `claude` pid 25180, filho do Cortex): ainda vivo, como esperado, porque o agente seguia READY. Não houve Task ativa.
- Após fechar o Cortex normalmente (16:21:56): `cortex-desktop` ausente e o `claude` do agente (25180) ausente. Restaram apenas `claude` 24276 e 28624 e `cmd` 15972, todos iniciados **antes** de o Cortex ser reaberto (16:19:46) e que pertencem às sessões do Claude Desktop e ao `Start.bat`, não ao Cortex. Zero processos novos deixados por esta execução.
- Ressalva: a regra "nenhum processo novo" foi checada pelo horário de início; não foi checada a árvore de pais.

## Classificação

**Falha de verificação.** A Task terminou COMPLETED e a Execution COMPLETED, mas o objetivo (`npm test` passando) não foi atingido e nada foi alterado.

Causa: o Cortex roda Claude Code com `--permission-prompts none` (README, limitações). Com isso o Claude Code negou `Edit` em `src/slug.js` e `Bash` para `npm test`, e o agente terminou com texto dizendo que não conseguiu e descrevendo a correção que aplicaria. O Cortex tratou o fim do turno como sucesso; não existe nenhum passo de verificação do resultado. É um achado de produto: um agente estruturado do Claude Code não consegue escrever nem executar nada neste modo, e a Task é marcada COMPLETED mesmo assim.

A execução é válida como linha de base para o WP-08 (ciclo de vida limpo, sem órfãos, 19 s), mas não demonstra um turno que altera código.

## Resultado final do agente (texto do Cortex, resumido)

"I could not make the fix, so `npm test` is still failing. Every write and shell action needs approval, and this session has no way to grant it." Lista o `Bash` (`npm test`) e o `Edit` em `src/slug.js` como negados e propõe a correção (`normalize("NFD")`, remoção de diacríticos e de pontuação, `trim`, espaços para `-`), "not run".

## Linhas relevantes do log (`%LOCALAPPDATA%\Cortex\logs\cortex.log`, UTC)

```
2026-10-19T19:19:47.116Z application.recovery  recovery.completed  agents_crashed=0 orphans_terminated=0 process_records_dropped=0 tasks_reconciled=0
2026-10-19T19:21:02.889Z application.orchestration  orchestrator.objective_created  objective_id=01a1559c-34a0-76df-a933-dbd1ad8e6f83 tasks=1
2026-10-19T19:21:02.909Z application.orchestration  orchestrator.task_dispatched  agent_id=01a1559b-8da4-7242-8f2c-50ad8e9335ad execution_id=01a1559c-34ab-7438-8161-5155cfc5fc13 task_id=01a1559c-34a0-76df-a933-dbd20030a0c2
2026-10-19T19:21:47.730Z application.lifecycle  core.draining  READY -> DRAINING
2026-10-19T19:21:48.187Z application.lifecycle  core.stopped  DRAINING -> STOPPED
2026-10-19T19:21:48.187Z bootstrap  mcp.stopped
```

O log não registra o fim da Task nem a causa; o fim (`finished_at` 1792437682272, outcome COMPLETED) está em `objectives.json`. Nenhum token ou credencial foi copiado.

## Pendências

- `%LOCALAPPDATA%\Cortex\projects.json` agora contém o projeto "WP-06 sandbox"; o backup está em `projects.json.wp06.bak`. Remover se não for mais necessário.
- A execução usou 1 das 10 autorizadas em D-09. Não foi repetida.

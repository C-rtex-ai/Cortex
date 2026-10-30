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

---

# Repetição com verificação (WP-07) — execução 2 de 10 (2026-10-22, sessão 05 da sprint)

Segunda execução real de D-09 (a primeira é a de cima). Uma Task, duas tentativas (a política padrão, `max_retries: 1`).

| Campo | Valor |
| --- | --- |
| Data | 2026-10-22, 16:18 a 16:19 UTC (13:18 no -03:00) |
| Árvore | `feat/s05-verification-flow` sobre `43d8f50`, com as alterações da sessão 05 sem commit; binário `target\e2e\debug\cortex-desktop.exe` (build de debug) |
| claude | 2.1.304 (Claude Code), login `claude.ai` (assinatura), interação estruturada, modelo `haiku` (`config.model`) |
| Dados | `CORTEX_DATA_DIR` isolado (fora de `%LOCALAPPDATA%\Cortex`); `config.json` com `verification.projects.wp06-sandbox = ["npm", "test"]` |
| Sandbox | clone do sandbox do WP-06 (`ddc8bfd`), `npm test` falha antes (exit 1) |
| Teto de custo | US$ 1,00 por execução. **Não medido**: o login é por assinatura e o Cortex não mostra custo nem tokens. Foram dois turnos curtos com `haiku` |

**Fluxo e tempos.** Agente `READY` às 16:18:36. Task criada pelo MCP (`create_objective`) às 16:18:36. `BLOCKED` às 16:19:30, 54,5 s depois, com duas tentativas:

| Tentativa | Turno | Verificação | Desfecho |
| --- | --- | --- | --- |
| 1 | o agente não conseguiu editar (`Edit` negado) e disse que não rodou o teste | `npm test` saiu com 1 em 922 ms | `FAILED(verification.failed)`, retry |
| 2 | recebeu a saída da verificação como contexto; o agente repetiu que a escrita foi negada | `npm test` saiu com 1 em 958 ms | `FAILED(verification.failed)`, Task `BLOCKED` |

A causa da Task: "`npm test` exited with 1 (expected 0): }". A última linha não vazia da saída do Node é `}`, o que torna a causa pouco útil; a evidência traz as caudas.

**Decisão.** Pela tela real (Tasks, aberta por script via CDP; o clique em Approve também foi disparado por script, não por uma pessoa):
- a linha de evidência mostrou o comando (`npm test`, esperado 0, prazo 600 s), o resultado (`failed · 1.0 s`), a cauda do `stdout` e o que o agente reportou (capturas `tasks-blocked-evidence.png` e `tasks-approved.png` em `target/tmp`-equivalente do scratchpad da sessão; não versionadas);
- `approve_task` com `execution_id: "not-the-attempt"` pelo MCP: `task.state_conflict`, Task continuou `BLOCKED`;
- Approve na tela: `COMPLETED` com `evidence: human_approval`, uma decisão (`approve`, origem `desktop`, aprovador `user`, `execution_id` da tentativa 2, `blocked_cause: verification.failed`);
- a mesma aprovação pelo MCP com esse `execution_id`: devolveu a Task `COMPLETED` com **uma** decisão.

**Resultado do sandbox.** Nenhum arquivo rastreado foi alterado (`git diff` vazio). Apareceu uma pasta `graft/` não rastreada: vem do hook global de `graft` do usuário que roda dentro do Claude Code, não do Cortex.

**Processos.** Antes do fechamento, os descendentes do app eram o `claude.exe` do agente e, abaixo dele, o servidor MCP `graft` que a configuração global do Claude Code inicia (`cmd` → `npx` → `node`), mais `conhost` e o WebView2. Nenhum `npm`, `node --test` ou `cmd` de verificação restou.

**O fechamento da janela não encerrou o app.** `CloseMainWindow` devolveu `True`, a janela e o WebView2 sumiram, mas o processo ficou vivo, sem janela, e o log parou em `task.human_decision`, sem `core.draining`. O depurador mostrou a thread principal ociosa em `GetMessageW` (laço do tao), o mesmo estado do F-02 / WP-02. Encerrei o app com `Stop-Process`: o Job Object levou o `claude.exe` e o `graft` junto (conferido por PID). Zero processos restantes, mas **não houve fechamento gracioso**; ver "Análise do fechamento".

**Classificação.** Fluxo de verificação e decisão: correto. Execução do agente: mesma limitação do WP-06 (permissões), sem correção de código pelo agente. Falha do fechamento: ver "Análise do fechamento".

## Análise do fechamento (2026-10-22)

O mesmo comando (`CloseMainWindow` num processo com `Get-Process` novo, 25 s de espera) contra instâncias isoladas, com e sem cliente CDP anexado e sem agente nem Task:

| Binário | Quando (UTC) | Resultado |
| --- | --- | --- |
| esta árvore | 16:18 a 16:27 | 7 instâncias: **5 ficaram vivas sem janela** (a da execução real e 4 de 6 vazias), 2 saíram (em 2 s) |
| HEAD `43d8f50`, sem as alterações da sessão (worktree, build próprio) | 16:40 | 4 de 4 saíram (43 ms a 1,1 s) |
| esta árvore e o HEAD, alternados, 4 rodadas | 16:43 em diante | 8 de 8 saíram (41 a 61 ms) |

- Nos casos presos não há `core.draining` (nas instâncias vazias o log termina em `mcp.started`). Só na execução real foi tirada a pilha: thread principal ociosa em `GetMessageW` no laço do tao e nenhuma janela de topo, o estado do F-02 / WP-02. Quando fecha, `core.draining` e `core.stopped` saem em dezenas de milissegundos.
- A alternância no mesmo período não mostra diferença entre as duas árvores, e as alterações da sessão não tocam janela, `main.rs` nem o ciclo de vida. Mas os 5 casos presos aconteceram **antes** do baseline ser testado; não foi possível provar que o HEAD também prenderia naquele intervalo. A causa do intervalo ruim não foi achada (não repetiu depois de 12 fechamentos seguidos). Hipóteses não testadas: um WebView2 ou perfil ainda ocupado por instâncias que eu encerrava com `Stop-Process` na mesma hora, ou a carga da máquina.
- A investigação pedida depois (seção seguinte) não reproduziu o travamento.

## Investigação do fechamento (2026-10-22, a pedido, harness do WP-02)

Harness: `target/tmp/wp02-close-trials/trials.ps1` (WP-02, não versionado), estendido com `-DefaultProfile` (o perfil WebView2 padrão do app, `dev.cortex.desktop`) e `-FreshProfile` (um perfil novo por teste), mais `under-load.ps1` (um laço ocupado por núcleo, 8), `kill-then-close.ps1` (uma instância morta com `Stop-Process` e outra logo depois, mesma porta CDP e mesmo perfil), `close-by-button.ps1` e `cdp-close.mjs` (clica no botão Close da janela sem moldura por CDP, o caminho de quem usa o app: JS, IPC, `window.close()`). Binário: `target/e2e/debug`, esta árvore.

| Condição | Fechamentos | Resultado |
| --- | --- | --- |
| `WM_CLOSE`, perfil isolado; sem CDP, com CDP e com agente `READY`; atraso de 0 a 5 s | 16 | 16 saíram (54 ms a 2 s), drain completo, zero órfãos |
| o mesmo, perfil padrão | 16 | 16 |
| instância A morta à força e B logo depois (mesmo perfil e porta CDP), `WM_CLOSE` em B | 6 | 6; o WebView2 não deixa nada vivo depois do kill |
| botão Close da janela por CDP; atraso de 0 a 5 s | 12 | 12 saíram, todos com `core.draining` |
| `WM_CLOSE`, 8 núcleos saturados (perfil padrão, e perfil novo por teste) | 16 | 16 saíram (84 ms a 788 ms) |
| esta árvore e o HEAD alternados (sessão anterior) | 8 | 8 |

**Não reproduzido.** 74 fechamentos sem um único app vivo sem janela, com e sem carga, com e sem agente, por `WM_CLOSE` e pelo botão. Os 5 casos presos da execução real ficam sem causa demonstrada.

**O que a carga mostrou (outro sintoma, já tratado).**
- Com a CPU saturada, de 1 a 4 processos do WebView2 da instância anterior ainda estavam vivos 500 ms depois de o app sair (o que o harness conta como órfão). Eles saem sozinhos; em carga normal são 0.
- Uma instância iniciada nessa hora às vezes não consegue criar a janela: em 2 de 18 inícios sob carga (um deles com as mesmas configurações da anterior e sem argumentos) o app registrou `window.unavailable` ("the WebView2 runtime did not create it"), drenou o Core por inteiro (`core.draining`, `core.stopped`, `mcp.stopped`) e saiu. É o tratamento do WP-02 funcionando; o usuário vê o app fechar sozinho ao abrir de novo logo depois de fechar, em máquina carregada.

**O que o código diz.** O app só sai quando o `tauri-runtime-wry` 2.11.4 recebe o evento `Destroyed` da última janela (`lib.rs:4310`): ele tira a janela do registro, emite `ExitRequested` e então `Exit`, que é onde o Core drena. Em `CloseRequested` o runtime só solta a sua referência à janela (`on_window_close`, `lib.rs:4469`); o `Destroyed` vem depois, pelo laço do tao. Se esse evento não chega, nada pede a saída, o laço fica ocioso em `GetMessageW`, não há janela e não há `core.draining`: exatamente o que foi visto na execução real. O que impediria o `Destroyed` nessas instâncias não foi achado.

**Conclusão e opções (as opções 2 e 3 foram implementadas depois, ver "Implementado").**
1. O defeito é intermitente e, depois de 74 tentativas, não se deixa reproduzir à vontade; as alterações da sessão 05 não têm relação (A/B e leitura do diff).
2. Barato e útil para pegar a próxima ocorrência: registrar no log do Core `window.close_requested`, `window.destroyed` e `core.exit_requested` (eventos do `run_return`), para ver em que ponto a cadeia para.
3. Contenção independente da causa, no molde de `guard_window_opening`: ao receber `CloseRequested` da janela principal, armar um prazo (por exemplo, 10 s); se o `Exit` não vier, registrar `window.close_stalled`, drenar o Core e sair. Transforma "vivo sem janela para sempre" em uma saída limitada. Sem repro, não dá para provar que ela cobre a causa; só o harness acima mostra que não atrapalha o fechamento normal.

### Implementado (2026-10-22, a pedido)

`apps/desktop/src-tauri/src/main.rs` (`run_return`), `state.rs` e `cortex-bootstrap` (`WindowStep`, `record_window_step`, `record_window_close_stalled`):

- **Registro da cadeia.** Cada passo do fechamento vai ao log do Core: `window.close_requested` e `window.destroyed` (com o rótulo da janela) e `window.exit_requested`, em nível info. Num fechamento normal a ordem é `window.close_requested`, `window.destroyed`, `window.exit_requested`, `core.draining`, `core.stopped`.
- **Guarda de saída limitada.** O primeiro `CloseRequested` da janela principal arma `guard_window_closing` (`WINDOW_CLOSE_TIMEOUT`, 10 s, num helper `guard_deadline` que `guard_window_opening` também usa). O `Exit` o desarma antes do drain, que pode levar mais que o prazo. Se o prazo vence, outra thread registra `window.close_stalled` (erro, com `waited_secs`), faz o drain do Core e sai com código 1. Um segundo pedido de fechamento não rearma.
- **Testes.** `main.rs`: o guarda de fechamento dispara quando o app não sai e fica quieto quando o `Exit` chega. `tests/lifecycle.rs`: os passos em ordem antes do drain, e `window.close_stalled` como erro antes do drain.
- **Verificação no app real.** Fechamentos normais pelo `WM_CLOSE` (sem CDP, com CDP e com agente) e pelo botão Close: 6 de 6 saíram, com a cadeia completa no log e sem `window.close_stalled`; mais 2 com o binário final. O travamento foi simulado com um patch descartável (o `ExitRequested` impedido por variável de ambiente, já removido; o `main.rs` voltou byte a byte): vivo aos 4 s com a janela já destruída; saída aos 10,0 s (10,03 a 10,09 s em três execuções), código 1, log `window.close_requested`, `window.destroyed`, `window.exit_requested`, `window.close_stalled`, `core.draining`, `core.stopped`, `mcp.stopped`, porta MCP livre e nenhum processo filho.
- **O que isso não prova.** O guarda encerra o app no estado visto (janela destruída, laço ocioso, sem `Exit`), mas a causa do `Destroyed` que não chegou continua desconhecida, e o travamento real não voltou a acontecer para provar a correção na ocorrência original. Se acontecer, o log agora mostra até onde a cadeia andou. O prazo de 10 s foi escolhido sem medir um fechamento lento de verdade: o mais lento visto foi 2,7 s (com agente), mas sob carga o fechamento nunca passou de 0,8 s.

# Operação integrada (S16) — execuções 3 a 6 de 10 (2026-10-29, sessão 16 da sprint)

Quatro execuções reais de D-09 feitas como parte da implementação da S16, no app real e pela tela real (WebView2 dirigido por CDP). O objetivo era ver o operador acompanhar e controlar um Objective de várias Tasks: paralelismo, causa de espera, pausa, retomada, interrupção, cancelamento e evidência.

| Campo | Valor |
| --- | --- |
| Data | 2026-10-29, 22:04 a 22:08 UTC (19:04 a 19:08 no -03:00) |
| Árvore | `feat/s15-flow-control` sobre `6c00d97`. Outra sessão fez commits às 18:40 que levaram a maior parte do código da S16 (tools e comandos novos, DTO, tela) junto com os da S14 e da S15; o restante (testes de ponta a ponta e de paridade, mapa de erros do MCP, documentos e ADR) estava sem commit nas medições; binário `target\e2e\debug\cortex-desktop.exe` (debug, build das 19:01) |
| claude / opencode | Claude Code 2.1.312 (login `claude.ai`, assinatura); OpenCode v2.1.4 |
| Dados | `CORTEX_DATA_DIR`, perfil do WebView2 (`WEBVIEW2_USER_DATA_FOLDER`) e sandbox isolados no scratchpad; `verification.projects.s16-sandbox = ["node", "check.js"]` (`check.js` sai com 0). O comando não pode levar `( )`: a validação do `config.json` recusa metacaracteres do `cmd` |
| Como | Objectives criados pelo MCP (`create_objective`, `max_retries: 0`, `timeout_secs: 240`) com prompts de uma palavra ("Reply with exactly the single word READY. Do not use any tools..."); a tela real lida e clicada por CDP (`element.click()`: o clique em Pause, Interrupt e Cancel foi disparado por script, não por uma pessoa) |
| Teto de custo | US$ 1,00 por execução. **Não medido**: o login é por assinatura e o Cortex não mostra custo nem tokens. O OpenCode não cobrou (ver a execução 3) |

**Execução 3: OpenCode (`opencode/big-pickle`), fan-out de quatro Tasks.** A `Prepare` falhou 0,8 s depois de começar: `Internal error: Free usage limit reached. Connect a provider or subscribe to OpenCode Go to keep going, or switch models.` As três dependentes terminaram `FAILED` com "A task it depends on failed", sem retry (`max_retries: 0`). É falha do provedor, não do Cortex, e nenhum trabalho foi feito. A tela real mostrou a causa e o grafo ("Step 1 · unblocks Left half (FAILED), Right half (FAILED)"). Com isso a alternância com o OpenCode ficou impossível hoje; o provedor `nvidia` que o `opencode auth list` mostra não foi usado, porque o custo dele é desconhecido.

**Execução 4: a mesma coisa, por engano.** Refeita com agentes do Claude Code, mas a Task não é presa a um Agent, e o despachante entregou a `Prepare` ao agente OpenCode que seguia `READY`: mesma falha. É o roteamento automático funcionando; o script passou a parar os agentes de outro runtime antes.

**Execução 5: Claude Code, fan-out de quatro Tasks e pausa pela tela.** Duas Tasks do mesmo passo, uma antes e uma depois. Tempos desde a criação do Objective:

| t | O que se viu |
| --- | --- |
| +0,4 s | `Prepare` `RUNNING` no agente A |
| +5,7 s | `Prepare` `COMPLETED` (verificação `node check.js` passou, handoff publicado); `Left half` `RUNNING` no agente B e `Right half` `RUNNING` no agente A, **ao mesmo tempo**; clique em Pause na tela |
| +7,0 s | Objective `PAUSED` (`flow.generation` 1, política `drain`); `Join` `CREATED` com `waiting.objective_paused`: "Its objective is paused: nothing of it starts until a person resumes it" |
| +9,1 e +9,5 s | as duas metades terminam sozinhas (`drain`); `Join` fica `READY` e não começa |
| +12,1 s | 2,5 s depois, `Join` segue `READY`, sem tentativa; geração 1 |
| +12,7 s | `resume_objective` pelo MCP; a tela acompanhou |
| +13,1 s | `Join` `RUNNING` |
| +16,5 s | Objective `COMPLETED`, geração 2 |

Quatro turnos, uma tentativa por Task: `Prepare` 5,1 s, `Left half` 3,9 s, `Right half` 3,5 s, `Join` 3,7 s. Todas `COMPLETED` com evidência `verification` (exit 0) e handoff `completed`. O modelo registrado nas tentativas foi `sonnet (Default Model)` (modo `auto`), não o `haiku` do `config` do Agent: a escolha do modelo de uma Task é da Decisão Automática, não do Agent. A pausa pegou as duas metades já rodando, então nada foi interrompido; o que ela segurou foi o `Join`.

Na tela (capturas no scratchpad da sessão; não versionadas): o cabeçalho do Objective `PAUSED` com Resume, Interrupt e Cancel, a linha "Paused · running attempts end by themselves", as duas metades `RUNNING` cada uma no seu agente e o `Join` dizendo por que espera; na tela de Tasks, as linhas "Step 1 · unblocks…", "Step 2 · after Prepare (COMPLETED) · unblocks Join (CREATED)" e, por Task, "Evidence · verification passed (exit 0) · Verification · node check.js exit 0 (expected 0) · Handed over".

**Execução 6: Claude Code, interrupção e cancelamento pela tela.** Uma Task que pede os inteiros de 1 a 60. O clique em Interrupt veio com o turno rodando havia 3,3 s. Em 0,7 s o Objective estava `PAUSED` (geração 1, política `interrupt`, decidido por `desktop`/`user`), a tentativa 1 `CANCELLED` com a causa `objective.paused`, e a Task `READY` com `waiting.objective_paused`, sem retry gasto; 0,4 s depois os dois agentes `READY`. O clique em Cancel levou o Objective a `CANCELLED` (geração 2) e a Task à causa `task.cancelled`. O turno real obedeceu à interrupção; o Supervisor não precisou parar o Agent.

**Processos.** Fechado por `CloseMainWindow`: o app saiu, o log tem `window.close_requested`, `window.destroyed`, `core.draining`, `core.stopped` e `mcp.stopped`, e os dois `claude.exe` dos agentes sumiram. O `msedgewebview2.exe` do perfil de teste ficou vivo alguns segundos depois da saída e já não existia na conferência seguinte (chamei `Stop-Process` nele; não distingui se saiu sozinho). O Cortex do usuário (`target\debug`, PID 25684, aberto às 18:16) ficou intacto: por ele o e2e precisou de um perfil de WebView2 próprio (sem isso a janela não abre: `window.unavailable`).

**Contas do limite D-09.**
- Pela convenção deste arquivo (uma execução é um cenário com suas tentativas): execuções 3 a 6, **6 de 10** no total.
- Em turnos de modelo: 7 nesta sessão (2 recusados pelo provedor OpenCode, sem custo; 5 do Claude Code, curtos), mais 3 das execuções 1 e 2: **10**. Pelo critério de turnos o limite está esgotado. Não fazer outra execução real sem o usuário dizer qual é a unidade de D-09.

**O que não foi visto de verdade.** Propor e aprovar um plano com o planner real (não gastei o turno de planejamento; a proposta e a aprovação estão cobertas com runtime fake); mover uma Task a outro Agent com runtime real; recuperação de uma queda do app com runtime real (a S15 cobre com o Core real e runtime fake); a interrupção e o cancelamento no OpenCode; um agente que corrige código (o Claude Code estruturado nega `Edit` e `Bash`, como nas execuções 1 e 2).

**Classificação.** Fluxo de operação (paralelismo, causa de espera, pausa, retomada, interrupção, cancelamento, evidência, mesmo estado na tela e no MCP): correto. Execução do agente: limitada como antes (só responde em texto). OpenCode: falha do provedor, fora do Cortex.

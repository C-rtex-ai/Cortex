# ADR 0009 — Runtime adapters: contrato v2, Codex por turno, OpenCode via ACP, health não bloqueante e interrupt

- **Status:** aceito (Sessão 7)
- **Data:** 2026-10-09
- **Contexto:** a S7 (TODO 7.1–7.7; Plan §10, §11, §23 "declarada", §47.7–47.9) generaliza a camada de runtime para o Core tratar Claude Code, Codex e OpenCode de forma uniforme, sem conhecer detalhes de CLI. Também traz o `interrupt` que a S6 adiou (ADR 0008). Ficam de fora: routing (S12), Task/Execution (S8), session binding e `attach` (S18), capability `confirmed` (S22).

## Decisões (confirmadas com o usuário)

1. **Adapters:** Claude Code (persistente, evoluído), **Codex por turno** (`codex exec --json`, retomado por `resume <thread_id>`) e **OpenCode persistente via ACP** (`opencode acp`). A escolha veio da sondagem dos CLIs instalados (abaixo).
2. **Contrato v2.** A estratégia `per_turn` muda operações obrigatórias: entre turnos a Session não tem processo. `process_id`, `stop` e `Exited` passam a admitir "sem processo". O resto (identity, models, health, interrupt, conclusão de turno, capabilities) é aditivo com padrão seguro. O adapter do Claude Code e o `FakeRuntime` foram migrados; o composition root continua registrando só adapters da versão do Core (`runtime.contract_unsupported` para os outros).
3. **UI:** sem seletor de runtime. O segundo e o terceiro runtimes são criados e validados pelo MCP (`create_agent` com `runtime_id`). A UI passa a mostrar o nome e a dica de modelo de cada runtime **vindos do Core** (`list_runtimes`), no lugar dos mapas fixos de `runtimes.ts`.
4. **Interrupt no MCP:** tool `interrupt_agent` (classe `control`, negada a Agent chamador), caso de uso `interrupt_agent_as`, `Action::InterruptAgent`.

## Evidência dos CLIs (sondagem em 2026-10-09, processos reais fora do repositório)

| | Claude Code 2.1.295 | Codex 0.160.0 | OpenCode 1.18.33 |
| --- | --- | --- | --- |
| Executável | `C:\Users\…\.local\bin\claude.exe` (instalador nativo) | `…\AppData\Local\Programs\OpenAI\Codex\bin\codex.exe` | No `PATH`, só o shim npm `opencode.cmd`; o binário nativo é `<npm>\node_modules\opencode-ai\bin\opencode.exe` |
| Modo estruturado | `-p --input-format/--output-format stream-json` (persistente, ADR 0003) | `exec --json` = **um processo por turno**; `app-server` persistente ainda *experimental* | `acp` = Agent Client Protocol (JSON-RPC 2.0 por linha no stdio), persistente |
| Prontidão sem modelo | `control_request{initialize}` | `codex login status` (sai 0, "Logged in using ChatGPT") | `initialize` (~1 s, devolve `agentInfo.version`) + `session/new` |
| Fim de turno | mensagem `result` (`success` / `is_error`) | `turn.completed` / `turn.failed`, e o processo sai ~1,5 s depois | resposta de `session/prompt` com `stopReason` (`end_turn`, `cancelled`, …) |
| Interrupt | `control_request{subtype:interrupt}` → `control_response` na hora; o turno acaba em `result` `error_during_execution` / `terminal_reason: aborted_streaming`; a Session segue | não há no `exec`; encerrar a árvore do processo do turno e depois `resume` **preserva o contexto** (verificado: o modelo lembrou uma palavra do turno 1 depois de o turno 2 ser morto) | notificação `session/cancel` → `stopReason: cancelled` em ~50 ms; a Session segue |
| Entrada durante o turno | aceita e enfileirada (`still_queued`) | não (um processo por turno) | não (um `session/prompt` por vez) |
| Stdin | EOF encerra (código 0) | **trava até EOF**, mesmo com o prompt em argumento ("Reading additional input from stdin...") | EOF encerra (código 0) em ~50 ms |
| Permissões | `--permission-prompts none` nega o que pediria aprovação (ADR 0003) | `--sandbox read-only` | por padrão o modo `build` **edita arquivos sem perguntar**; com `OPENCODE_PERMISSION={"edit":"ask","bash":"ask","webfetch":"ask"}` e o pedido `session/request_permission` respondido com a opção de rejeição, a edição não acontece e o turno termina normalmente. `"deny"` quebra o tier gratuito ("OpenCode's free tier can only be used from within OpenCode") |
| Versão do CLI | `system/init.claude_code_version` (após a 1ª mensagem) | não informada no `exec --json` | `initialize.result.agentInfo.version` |

## Adapters

Cada adapter vive no seu crate (`cortex-runtime-claude-code`, `cortex-runtime-codex`, `cortex-runtime-opencode`). Depende só de `cortex-domain` (teste de arquitetura), lança processos só pelo `ProcessPort` e traduz argumentos, transporte e saída. Os três são registrados por `production_runtimes`, cada um com `runtimes.<id>.executable` do `config.json`.

| | Claude Code | Codex | OpenCode |
| --- | --- | --- | --- |
| Estratégia | `persistent` | **`per_turn`** | `persistent` |
| Capabilities declaradas | `interactive_terminal`, `interactive_input`, `interrupt`, `streaming`, `turn_completion` | `interrupt`, `streaming`, `turn_completion` | `interrupt`, `streaming`, `turn_completion` |
| Executável | configurado ou `claude.exe` no `PATH` | configurado (só `.exe`; outro → `runtime.invalid_config`) ou `codex.exe` no `PATH` | configurado (não `.cmd`/`.bat`), `opencode.exe` no `PATH`, ou, numa pasta do `PATH` com o shim `opencode.cmd`, o `node_modules\opencode-ai\bin\opencode.exe` dela (layout global do npm) |
| Prontidão | `control_request{initialize}` | `codex login status` = 0 (processo próprio, owner da Session, some antes do `READY`; a saída não vira Output) | `initialize` → `session/new{cwd, mcpServers: []}` → `session/set_config_option{configId: "model"}` se houver `model` |
| Turno | uma linha `user` no stdin | `codex exec --json --skip-git-repo-check --sandbox read-only --cd <projeto> [--model M] [resume <thread_id>] -`, prompt no stdin + `close_stdin` | `session/prompt` |
| Fim de turno | `result` (sucesso → `Completed{result}`; `is_error` → `Failed`) | quando o processo do turno some: `Completed` (último `agent_message`) se houve `turn.completed`, `RuntimeError` se `turn.failed`/`error`, `ProcessExited` se saiu sem resultado | `stopReason`: `end_turn` → `Completed{texto}`, `cancelled` → `Interrupted`, outro → `RuntimeError` |
| Interrupt | `control_request{subtype: interrupt}`, espera o `control_response` por até 10 s (`runtime.interrupt_failed` se recusado, sem resposta ou com o processo morto); "Turn interrupted." na saída | encerra a árvore do processo do turno (stdin já fechado: nada cooperativo a pedir); o próximo turno usa `resume` | notificação `session/cancel`; pedidos de permissão pendentes recebem `cancelled` |
| Saída | blocos `text` de `assistant`, stderr | `agent_message` (uma linha por linha), item `error` como `Error: …`, stderr | `agent_message_chunk` em buffer até `\n` (o resto antes do `TurnEnded`), stderr |
| Permissões | `--permission-prompts none` (ADR 0003) | `--sandbox read-only` | `OPENCODE_PERMISSION={"edit":"ask","bash":"ask","webfetch":"ask"}` (variável do adapter, só se o pedido não trouxer uma com esse nome); `session/request_permission` respondido com `reject_once` (senão `reject_always`, senão `cancelled`) e a linha `Denied <kind>: <title>`; `fs/*`, `terminal/*` e o resto → JSON-RPC `-32601` |
| Versão do CLI | `system/init.claude_code_version` | — (o JSONL não a traz) | `initialize.agentInfo.version` |
| Modelo (`config.model`) | `--model` | `--model` (antes de `resume`; modelo inexistente → 400 do serviço no turno) | `session/set_config_option`; modelo inexistente → `-32602` → `runtime.invalid_config` |

Detalhes que valem como contrato de cada adapter:

- **Codex:** o `thread_id` só vira argumento se for `[A-Za-z0-9-]` (até 128) e não começar com `-` (senão `--last` viraria flag). Um processo de turno ainda vivo 10 s depois do último evento é encerrado por um watchdog numa thread própria: nenhum sobra entre turnos. `interrupt` e `stop` usam 200 ms de graça. Um turno cortado por `stop` termina como `ProcessExited` antes do `Exited` único. `send` durante um turno → `runtime.turn_in_progress`. Modo terminal → `runtime.capability_missing`.
- **OpenCode:** o observer responde a pedidos do CLI (handshake, permissões) escrevendo no stdin por um `Weak` do handle, sem nunca chamar `stop`. `send` durante um prompt → `runtime.turn_in_progress`. Saída inesperada do processo → `Exited(Some)`, que o Core trata como crash, como no Claude Code. Observação: `OPENCODE_PERMISSION` sobrepõe a configuração do próprio usuário (verificado: com `permission.edit: allow` no config do usuário, a edição foi negada).
- **Claude Code:** um `result` com falha é `Interrupted` se o CLI disse `aborted_streaming` ou se um interrupt aceito foi enviado durante aquele turno; um interrupt ocioso, recusado ou perdido não contamina a próxima falha. O modo terminal não emite `TurnEnded` e recusa `interrupt`. Os modos NDJSON (S4) e ConPTY (S5.1) não mudaram em mais nada.

## Contrato v2 (`cortex-domain::runtime`)

`RUNTIME_CONTRACT_VERSION = 2`. O texto normativo está nos docs do módulo; o resumo:

- **Identidade e declarações** (baratas, nunca bloqueiam): `identity() → RuntimeIdentity { runtime_id, display_name, adapter_version, cli_version? }` (obrigatório), `capabilities() → RuntimeCapabilities`, `models() → ModelSupport { selectable, hint? }` (padrão: não seleciona modelo; o catálogo é da S18/S22).
- **Capabilities, estado `declared`** (Plan §23.3), todas com padrão "não suportado": `interactive_terminal` (ADR 0006), `interactive_input` (aceita entrada durante um turno), `interrupt`, `streaming` (saída chega durante o turno), `turn_completion` (todo turno termina com um evento), mais `process_strategy: persistent | per_turn`. `git`, `file_edit`, `resume` e `mcp` não entram: nenhum adapter da S7 os oferece de verdade (os três rodam em modo que nega edição e comandos, e nenhum retoma sessão existente do CLI).
- **`health(cid) → Result<HealthReport, CortexError>`** (obrigatório): diz se o runtime pode iniciar agora (resolve o executável) e, se não, por quê, com remediação. **Não lança processo.**
- **Session:** `process_id() → Option<ProcessId>` (o processo que roda a Session agora; `None` entre turnos de uma `per_turn`; nunca bloqueia), `wait_ready`, `send` (recusa `runtime.turn_in_progress` durante um turno sem `interactive_input`), **`interrupt()`** (padrão: `runtime.capability_missing`; sem turno rodando não faz nada), `terminal()`, `stop() → Option<ProcessExit>` (idempotente; `None` quando não havia processo).
- **Eventos:** `Output`, `Terminal`, **`TurnEnded(TurnOutcome)`** e, por último e uma vez só, `Exited(Option<ProcessExit>)`, que agora significa **"a Session acabou"**, não "um processo acabou": os processos de uma `per_turn` vêm e vão sem ele. `TurnOutcome = Completed { result? } | Failed { cause: TurnFailure { kind: Interrupted | RuntimeError | ProcessExited, message } }`, emitido uma vez por turno, depois da saída do turno e, em `per_turn`, depois que o processo do turno sumiu.
- **Ambiente:** as variáveis do pedido (credencial MCP da S6) chegam a **todo** processo da Session sem mudança. O adapter pode acrescentar variáveis de configuração do próprio CLI (o OpenCode acrescenta `OPENCODE_PERMISSION`), nunca com um nome do pedido.
- **Erros padronizados** (construtores no módulo): `runtime.capability_missing` (`capability_missing`), `runtime.turn_in_progress` (`turn_in_progress`), `runtime.unsupported_in_terminal_mode` (agora também para `interrupt`), e os já existentes `runtime.not_installed`, `runtime.invalid_config`, `runtime.start_failed`, mais `runtime.interrupt_failed` (novo). Saída de processo continua `ProcessExit { state, exit_code }`.

**Migração v1 → v2:** `process_id` passa a devolver `Option` (`Some` sempre num adapter persistente), `stop` devolve `Some(exit)`, `Exited(exit)` vira `Exited(Some(exit))`, e `identity`/`health` são implementados. Nada mais muda num adapter persistente; um adapter v1 é recusado no boot com `runtime.contract_unsupported`.

**Porta do Process Manager:** `ProcessHandle::close_stdin` (aditivo; o padrão recusa com `process.stdin_not_closable`). O `LocalProcesses` fecha o stdin de um processo `Pipes` (EOF) sem encerrá-lo; o Codex precisa disso.

**Suite de contrato** (evolução de `testing::runtime_contract`, sem suite paralela): versão, identidade, health limitado (e, com `without_executable`, `unavailable` com remediação e start sem processo), start→send→stop sem processo e com um `Exited` por último, stop idempotente, send depois do stop, ambiente repassado a todo processo, start que falha sem processo; **por grupo de capability**: saída não pedida (persistentes); turno concluído, turno com falha que mantém a Session, entrada durante o turno conforme `interactive_input` (`turn_completion`); interrupt que termina o turno e mantém a Session, ou recusa explícita (`interrupt`); dois turnos sem processo entre eles e com o mesmo owner, turno que cai sem derrubar a Session, stop durante o turno (`per_turn`); terminal (ADR 0006). O harness ganhou `set_turns(Complete | Fail | Hold)`, `launched_owners` e `without_executable`. Roda contra o `FakeRuntime` (persistente, terminal, com turnos e por turno) e contra os três adapters reais.

## Core

- **Conclusão de turno (7.2):** o `SessionEvents` repassa `TurnEnded` a `SessionRegistry::record_turn`, que publica **`session.turn_completed`** (`result`, cortado em 4 096 caracteres com `result_truncated`) ou **`session.turn_failed`** (`cause` = `interrupted` | `runtime_error` | `process_exited`, `message`). Só da Session atual e `ACTIVE`; nada de `BUSY`, Task ou Execution (`agent.completed` continua inexistente, Plan §18.2). Os dois entram no feed de eventos do MCP (`poll_agent_events`), o que fecha a limitação da S6 de não haver leitura do resultado pelo MCP.
- **Interrupt:** `CortexApi::interrupt_agent(_as)`, ação `control`. Ordem: capability (`runtime.capability_missing`, nunca simulado) → modo terminal (`runtime.unsupported_in_terminal_mode`) → `READY` com Session ativa (`agent.state_conflict`) → `RuntimeSession::interrupt`. O Agent continua `READY`; o turno termina como `session.turn_failed{cause: interrupted}`.
- **`per_turn` (7.4):** a reserva de slot é da Session (ADR 0005), então os processos dos turnos rodam dentro dela; cada um é lançado pelo `ProcessPort` com o owner da Session, gravado em `processes.json` e coberto pelo recovery como qualquer outro. Entre turnos não há processo, e a Session segura o slot até o stop.
- **Health (7.5):** `runtimes.rs` (Application) mantém a última saúde de cada runtime (`unknown | available | unavailable`, com código, mensagem e remediação). Um check roda o `health` do adapter numa thread própria, limitado a **5 s** por outra thread, **fora de qualquer lock e de qualquer caso de uso de escrita**; nunca dois ao mesmo tempo para o mesmo runtime (um check que estourou o prazo continua contando até a thread voltar, e o resultado tardio substitui o timeout). Roda no boot (depois do `READY`) e quando uma superfície lista os runtimes e o resultado tem mais de 60 s: nada de polling contínuo. Mudança de estado ou de código → **`runtime.health_changed`** (`from`, `to`, `code?`, `message?`) e log `runtime.health_changed` (`Warn` quando indisponível). Timeout = `runtime.health_timeout`.
- **Registry (7.6):** a `RuntimeRegistryPort` ganhou `runtimes()` (lista ordenada por id), sem segundo mecanismo. `create_agent` continua validando `runtime_id` por ela (`agent.runtime_not_registered`). Os três adapters são sempre registrados; um CLI ausente vira health `unavailable` e start com `runtime.not_installed`, nunca falha de boot (I-L5).
- **Descoberta para as superfícies:** `CortexApi::list_runtimes(_as)` (ação `read`, não espera health) → `RuntimeView` (identity, `process_strategy`, capabilities declaradas, `model_selectable`, `model_hint`, health). MCP: tool **`list_runtimes`** (`capability_state: "declared"`). Desktop: command `list_runtimes`.

## Verificação 7.7: strings de CLI só nos adapters

`crates/cortex-bootstrap/tests/architecture.rs::no_cli_string_lives_outside_the_runtime_adapters` varre o código de produção fora de `crates/cortex-runtime-*`: `src/` de todo crate, o host desktop e `apps/desktop/ui/src`. Falha se encontrar executáveis (`claude.exe`, `codex.exe`, `opencode.exe`, `opencode.cmd`), flags (`--input-format`, `--output-format`, `stream-json`, `--permission-prompts`, `--skip-git-repo-check`, `--sandbox`, `--model`), mensagens e campos de protocolo (`control_request`, `control_response`, `error_during_execution`, `aborted_streaming`, `thread.started`, `turn.completed`, `turn.failed`, `item.completed`, `agent_message`, `session/new`, `session/prompt`, `session/cancel`, `session/request_permission`, `stopReason`) e variáveis de configuração de CLI (`OPENCODE_PERMISSION`). Um segundo teste prova que a varredura não é vazia: ela acha uma flag em código de produção e ignora a mesma string num módulo de teste.

**Escopo decidido:**
- **Permitido:** o `runtime_id` como dado. É um identificador do Core: registrado, persistido em `agents.json` e usado como chave em `config.json`. O `DEFAULT_RUNTIME_ID = "claude-code"` da UI fica.
- **Permitido:** nomes de produto em prosa e documentação.
- **Fora da varredura:** testes. Os diretórios `tests`/`test`, os arquivos `tests.rs` e os módulos `#[cfg(test)] mod tests` usam linhas de comando reais como dado (a tabela Processes mostra o comando do SO), e os testes de integração dirigem os CLIs reais.
- **Na UI:** nenhum `if runtime == …`. Nome e dica de modelo vêm do Core.

## Catálogo de erros introduzido

- **Usuário:** `runtime.capability_missing` (agora genérico, de qualquer capability: interrupt, terminal), `runtime.turn_in_progress`, `runtime.unsupported_in_terminal_mode` (também para `interrupt`) e `runtime.invalid_config` (executável do Codex que não é `.exe`; modelo que o OpenCode não conhece).
- **Integração:** `runtime.interrupt_failed`, `runtime.health_timeout` (só no health, nunca como erro de caso de uso) e `runtime.send_failed` (Codex/OpenCode: entrada não entregue ou Session encerrada).
- **Interno:** `process.stdin_not_closable` (padrão da porta).
- **Eventos novos:** `session.turn_completed`, `session.turn_failed`, `runtime.health_changed`.
- **Log novo:** `runtime.health_changed` (`Warn` quando indisponível).

## Revisão crítica

Dois revisores em paralelo, só leitura, com lentes distintas.

Lente de concorrência e ciclo de vida, 3 achados, todos corrigidos e com teste:

1. **Codex, médio.** O `stop` podia emitir `Exited` antes do `TurnEnded` de um turno cujo processo acabara de sair sozinho. A janela ficava entre tirar o run do estado e marcá-lo reportado. Um `send` nessa janela também abria o turno seguinte antes do fim do anterior. Agora o `stop` e o `send` esperam o reporte pendente (`reported < runs`), e um run cujo spawn falhou conta como reportado. Teste: um sink segura o `TurnEnded` enquanto o `stop` roda, e o `Exited` sai por último.
2. **OpenCode, baixo.** O `session/cancel` podia ultrapassar o `session/prompt` que deveria cancelar, ou atingir o prompt seguinte. Agora um mutex do adapter serializa registrar+escrever o prompt e decidir+escrever o cancel.
3. **OpenCode, baixo.** Um `session/request_permission` com mais de 1 MiB, truncado pelo Process Manager, nunca era respondido e travava o turno. Agora o `id` e o `method` são lidos do início da linha e o pedido é recusado (`cancelled`, linha `Denied`).

Lente de contrato e arquitetura (o checklist da sessão): itens 1 a 9 limpos. Não há string de CLI nem `if runtime == …` fora dos adapters, nem segundo registry ou segunda suite. Nenhuma capability é simulada e o health não bloqueia. Os processos `per_turn` têm owner, slot e recovery. Não houve regressão de NDJSON, ConPTY ou ambiente da Session, nem escopo de S8/S12/S18/S22, nem segredo em log ou evento. Três achados, corrigidos:

1. **Médio.** `runtime.turn_in_progress` chegava ao cliente MCP como `kind: invalid_argument`. Agora é `state_conflict`, como `agent.state_conflict`, com caso no teste da tabela.
2. **Baixo.** A lista da 7.7 não tinha mecânicas que os adapters usam. Entraram `--verbose`, `--json`, `--cd`, `--cwd`, `"exec"`, `"acp"`, `login status` e `session/set_config_option`, sem falso positivo no código do Core.
3. **Baixo.** Toda falha de start do Codex sugeria `codex login`. Agora a remediação segue a causa: `codex login status` que falhou → `codex login`; parado antes de ficar pronto → iniciar de novo; sem resposta no prazo → conferir se o Codex responde; caminho do projeto que não é Unicode → mover o projeto.

Ajuste de testes: o check de health do boot publica `runtime.health_changed` e loga em threads próprias, a qualquer momento. Os helpers dos testes do bootstrap que comparam a sequência exata de eventos e de log passam a ignorar esse fato assíncrono, e cada teste que o verifica o faz à parte.

## Validação

**Testes automatizados** (2026-10-10, depois das correções da revisão):

- `cargo fmt --all --check` e `cargo clippy --workspace --all-targets -- -D warnings`: limpos.
- `cargo test --workspace --exclude cortex-desktop`: **503 passaram, 0 falharam, 7 ignorados** (os opt-in que dirigem CLIs reais). `cargo test -p cortex-desktop`: 22 passaram. `cargo check -p cortex-desktop`: ok. Vitest: **243 passaram**; o build do frontend e o da landing passaram.
- Contagens por área:
  - domínio: contrato, fakes, suite contra 4 fakes, `record_turn`;
  - adapters: Claude Code 36, Codex 36, OpenCode 41, cada um com a suite completa;
  - Application: interrupt, turnos, `per_turn` × slot, health em segundo plano/timeout/indisponível;
  - MCP: catálogo de 10 tools, `interrupt_agent`, `list_runtimes`, kinds;
  - bootstrap: os três adapters de produção sem CLI → boot ok e `unavailable`;
  - 7.7 com prova de detecção.
- Testes reais opt-in, rodados depois das correções:
  - `codex` (0.162.1 por `CORTEX_CODEX_EXECUTABLE`): 1/1 em 11,3 s, dois turnos com `resume` e nenhum processo entre eles;
  - `opencode`: 2/2 em 15,3 s, dois turnos e uma edição negada com o turno completo;
  - `real_claude_code_completes_a_turn`: 1/1, rodado pelo agente do adapter.

**E2E na app real** (2026-10-10), com `target/debug/cortex-desktop.exe`, dados isolados em `CORTEX_DATA_DIR`, CDP no WebView2 e um cliente MCP cru em Node:

- **Boot.** O health de boot achou os três runtimes: Claude Code em `~\.local\bin\claude.exe`, OpenCode pelo layout do npm (`…\npm\node_modules\opencode-ai\bin\opencode.exe`) e Codex. `tools/list` traz 10 tools, e o `list_runtimes` do desktop dá os nomes vindos do Core.
- **Roteiro pela via MCP, por runtime:** `create_agent(runtime_id)` → `start_agent` (`READY`) → `send_message` → `session.turn_completed` com a resposta e a mesma resposta no `agent_output`, que é o que o console mostra → `send_message` de um texto longo → `interrupt_agent` → `session.turn_failed{cause: interrupted}` com o Agent ainda `READY` → turno seguinte completo → `stop_agent` (`STOPPED`), sem processo.
  - Claude Code 2.1.296: 17/17. O interrupt é real, a Session sobrevive e o turno seguinte responde.
  - OpenCode 1.18.33, modelo gratuito `opencode/big-pickle`: interrupt por `session/cancel`; turno seguinte e stop ok.
  - Codex 0.162.1: 20/20. Nenhum processo com o Agent `READY` nem entre turnos; durante o turno, um processo `codex.exe exec …` com o owner da Session e o Cortex como pai. O interrupt encerrou a árvore do turno, e o turno seguinte, com `resume`, respondeu.
- **Codex ausente e auto-update.** Na primeira rodada o Codex estava `unavailable` (`runtime.not_installed`, com a remediação `runtimes.codex.executable`). O auto-update do próprio Codex tinha removido o `codex.exe` do pacote 0.160.0 apontado pelo `PATH` (`~\.codex\packages\standalone\current`) e baixado a 0.162.1 sem trocar o link. O start do Agent falhou com a mesma remediação e o Core seguiu. Com `runtimes.codex.executable` apontando para a 0.162.1, o roteiro passou. Isso valida na app real o caminho "CLI ausente → `unavailable` com remediação" e o executável configurado.
- **Regressão V1.0 na janela real** (UI via CDP, 10/10):
  - **estruturado:** diálogo New agent (o campo Runtime mostra "Claude Code" vindo do Core) → Start → `READY` → envio pelo console → a resposta aparece no console → Stop → `STOPPED`;
  - **terminal:** diálogo com Interaction = Terminal → Start → a TUI real do Claude Code desenha no card (o diálogo de confiança da pasta) → Stop → `STOPPED`.
- **Cliente MCP real:** o Claude Code 2.1.296 (`claude -p --model haiku --strict-mcp-config --mcp-config …`) chamou `list_runtimes` e `list_agents` e listou `claude-code persistent`, `codex per_turn` e `opencode persistent`, todos `available` e com as capabilities declaradas. O JSON com o token foi apagado em seguida.
- **Encerramento** (`CloseMainWindow`):
  - código 0;
  - nenhum processo de runtime remanescente;
  - `processes.json` vazio;
  - log com `core.draining → core.stopped → mcp.stopped`;
  - o log não contém o token do usuário, `Bearer`, credencial de Session nem o e-mail da conta que o `initialize` do Claude Code devolve.
- **Observação de ambiente.** No primeiro start do Claude Code o handshake levou ~43 s porque o CLI se autoatualizou nesse momento (2.1.295 → 2.1.296). Na rodada seguinte, 2,1 s.

## Limitações

- **Codex:**
  - roda em `--sandbox read-only` e o OpenCode nega o que pediria aprovação, como o modo estruturado do Claude Code: nenhum dos três edita arquivos até o Permission System (V2);
  - não informa a versão (`cli_version` vazio);
  - o stderr dele (logs de tracing, como `codex_memories_write`) aparece na saída do Agent, como o stderr de qualquer runtime;
  - ao retomar com outro modelo, ele avisa como `Error: …` na saída;
  - o auto-update standalone dele pode deixar o `PATH` sem `codex.exe` até a troca do link: nesse caso o health mostra `unavailable` e a remediação manda configurar o executável.
- **OpenCode:** `OPENCODE_PERMISSION` sobrepõe a configuração de permissões do próprio usuário. O tier gratuito recusa `"deny"` (por isso `"ask"` + recusa).
- **Interrupt:**
  - no Codex é forçado: a árvore do turno é encerrada, e o turno parcial fica no histórico do Codex, que a retomada aceita;
  - no modo terminal do Claude Code o interrupt é a tecla Esc do próprio TUI, e a API recusa.
- **Conclusão de turno:** um processo que morre no meio de um turno de um runtime persistente não gera `TurnEnded`: o `Exited` e o `CRASHED` dizem o fim.
- **UI:** não há seletor de runtime nem botão de interrupt (decisão 3). Agents de Codex e OpenCode são criados pelo MCP e operados pelo MCP ou pelo console da UI. A UI mostra o nome que o Core devolve.
- **Fora da S7:** capabilities `confirmed`, catálogo de modelos, `attach`/`resume` de sessão existente do CLI e a configuração MCP delegada ao CLI (S18/S22).

## Como executar

```bash
cargo test --workspace --exclude cortex-desktop
```

Testes reais, opt-in. Cada um usa o CLI instalado e logado e gasta poucos tokens; o do OpenCode usa um modelo gratuito:

```bash
cargo test -p cortex-bootstrap --test runtime real_claude_code_completes_a_turn -- --ignored
```

```bash
cargo test -p cortex-bootstrap --test codex -- --ignored
```

```bash
cargo test -p cortex-bootstrap --test opencode -- --ignored --test-threads=1
```


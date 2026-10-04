# ADR 0003 — Primeiro runtime real: Claude Code

- **Status:** aceito (Sessão 4)
- **Data:** 2026-10-04
- **Contexto:** a S4 (TODO S4; Plan §4.1, §9.5–9.7, §10–12, §18.7, §47) integra o primeiro CLI real atrás da fronteira de runtime da S3 (ADR 0002 §4 e §7), sem levar detalhes de CLI ao Core. O runtime foi escolhido depois de sondar os CLIs instalados, não por suposição (Plan §11.2).

## Decisão de runtime

Comportamento **verificado localmente** com Claude Code 2.1.289 e Codex 0.160.0 (sondagem com processos reais, fora do repositório).

| | Claude Code | Codex |
| --- | --- | --- |
| Executável | `claude.exe` nativo no `PATH`; spawn direto, sem shell | `codex.exe` nativo, só no `PATH` do usuário (não no da sessão que o testou: Plan §47.4) |
| Sessão persistente | `-p --input-format stream-json --output-format stream-json --verbose`: um processo, vários turnos por stdin | `app-server` (JSON-RPC, marcado *experimental*; 104 métodos, 83 notificações, 10 pedidos servidor→cliente que precisam de resposta). `exec --json` = um processo por turno |
| Prontidão sem modelo | `control_request{subtype:"initialize"}` → `control_response` (10 ms a 1,5 s) | `initialize` (pelo schema) |

- **Selected runtime:** Claude Code (`runtime_id` `claude-code`).
- **Why:** é persistente e documentado (o transporte do Agent SDK). Tem um handshake de prontidão que não gasta tokens e uma parada cooperativa (EOF → código 0 em < 1 s). As falhas são distinguíveis, e o adapter é pequeno: 2 mensagens de entrada e ~4 tipos de evento. O `app-server` do Codex é experimental e grande, e travaria turnos à espera de respostas de aprovação; o `exec` exige a estratégia `per_turn` (TODO 7.4).
- **Startup mechanism:** `claude.exe -p --input-format stream-json --output-format stream-json --verbose --permission-prompts none [--model M]` no diretório raiz do Project. O executável vem de `runtimes.claude-code.executable` (config.json, caminho absoluto) ou do primeiro `claude.exe` no `PATH`. O shim `.cmd` do npm não é aceito, porque exigiria shell.
- **Input mechanism:** uma linha JSON `{"type":"user","message":{"role":"user","content":…}}` por mensagem, serializada pelo adapter. Uma linha malformada derruba o CLI (verificado), então só o adapter escreve no stdin.
- **Output mechanism:** NDJSON no stdout. Viram saída para o usuário: o texto dos blocos `text` de `assistant` (uma linha por linha de texto) e `result` com `is_error` ("Turn failed: …"). Linhas que não são JSON passam como estão. stderr passa como estão. O restante (`system`, `rate_limit_event`, `result` de sucesso…) é ignorado por enquanto.
- **Termination mechanism:** fechar o stdin (cooperativo) → 5 s de graça → `TerminateJobObject` na árvore inteira.
- **Failure detection:** diretório inválido ou executável ausente → falha **no spawn** (`process.spawn_failed`) ou antes dele (`runtime.not_installed`). Iniciar e sair antes do handshake → `runtime.start_failed`, com o código de saída e a última linha do stderr (ex.: `error: unknown option`). Isso vale também quando ele sai antes de ler o pedido de `initialize`: o adapter então para o processo e reporta o mesmo erro. Handshake recusado ou sem resposta em 60 s → `runtime.start_failed`. Saída não pedida depois de `READY` → `runtime.exited_unexpectedly`.
- **Known limitations:** `--permission-prompts none` nega tudo o que pediria aprovação (edições, comandos), até existir o Permission System (V2). A config do Agent aceita só `model`; outra chave falha no start (`runtime.invalid_config`), não no create. `interrupt` e conclusão de turno normalizada não estão implementados (S7 7.1/7.2). O `session_id` do Claude (retomada) não é guardado (S18). O ambiente do Cortex é herdado sem filtro: iniciar a partir de um terminal do Claude Code não mudou o comportamento observado.
- **Adapter responsibilities:** executável, argumentos, protocolo stream-json, prontidão, tradução de saída, validação das chaves de config que entende, mecanismo cooperativo de parada.
- **Core responsibilities:** estados de Agent, Session e Process, admissão (um start por Agent), prazos (prontidão 60 s), limpeza em cada falha, tradução de fatos em transições, buffer de saída, shutdown.

## Arquitetura

```text
CortexApi (start/stop/send/output)          ← Application: orquestra, nunca segura lock durante I/O
  ├─ AgentManager       → estado do Agent (+ causa persistida de FAILED/CRASHED)
  ├─ SessionRegistry    → estado da Session, ≤ 1 por Agent, saída do Agent (ring buffer)
  └─ RuntimeRegistryPort → AgentRuntime (adapter cortex-runtime-claude-code)
                             └─ ProcessPort (LocalProcesses: Job Object por árvore) → claude.exe
```

1. **Agent ≠ Session ≠ Process.** O `Agent` continua sem campos de Session/Process. A Session vive no `SessionRegistry` (domínio, volátil). Ele e o `AgentManager` formam o "Agent Manager" do Plan §59, separados para que o `AgentManager` continue dono só do estado do Agent (ADR 0002 §7). O Process vive no Process Manager (`LocalProcesses`, infraestrutura), dono da máquina `ProcessState` (Plan §9.5). Cada Process tem um owner (`session_id` → `agent_id`); o PID só aparece nos eventos.
2. **Contrato mínimo.** `AgentRuntime { runtime_id, start }` + `RuntimeSession { process_id, wait_ready, send, stop }` + eventos por `RuntimeEventSink` (`Output`, `Exited`). A prontidão é separada do `start` para que um stop alcance um start travado (ele mata o processo, o `wait_ready` retorna). `health` **não** foi implementado: não tem consumidor antes da S7 (7.5, health com timeout). O registry segue a porta da S3: `runtime(id) → adapter`, com `is_registered` derivado.
3. **Crate por adapter.** `cortex-runtime-claude-code` depende só de `cortex-domain` (verificado pelo teste de arquitetura): fala com processos apenas pela `ProcessPort` e não pode depender de outro adapter (Plan §6.5). Strings e flags do CLI só existem nele; o composition root o registra (`production_runtimes`).
4. **Process Manager no Windows** (dependência nova `windows-sys` 0.61, só declarações, já presente no lock via Tauri). Cada processo é criado com `CREATE_SUSPENDED | CREATE_NO_WINDOW`, associado a um Job Object próprio com `KILL_ON_JOB_CLOSE` e só então retomado (o `std` estável não associa o job na criação). Um leitor por stream (linhas de até 1 MiB) e um waiter por processo. Quando o principal sai, o waiter encerra o resto da árvore, espera os leitores e confirma o job vazio. Depois publica `process.*`, nunca antes de `process.started`, e só então avisa o observador. `stop` fecha o stdin, mesmo que uma escrita o esteja usando no momento, e retorna depois do aviso. Chamado de dentro desse aviso (observador ou subscriber do `process.*`), ele devolve a saída na hora, em vez de esperar por si mesmo. Soltar o handle de um processo vivo encerra a árvore; o de um processo que já saiu não vira `KILLED`.
5. **Concorrência:** threads do `std`, sem runtime assíncrono. Cada Session tem um dono por vez, que a encerra (`finish`): o start até `ACTIVE`, depois o stop (`CLOSING`) ou o tratamento da saída (`LOST`). Os demais esperam numa `Condvar` (`wait_until_finished`). Os eventos de Session usam a mesma caixa de saída do `AgentManager` (extraída para `event::Outbox`): entrega na ordem do commit, fora de locks, reentrância segura.

## Tradução de lifecycle

| Fato | Process | Session | Agent |
| --- | --- | --- | --- |
| `start` aceito | — | `OPENING` | `→ STARTING` (conflito: `agent.state_conflict`) |
| handshake respondido | `RUNNING` | `ACTIVE` (`session.opened`) | `→ READY` |
| falha antes de `READY` (spawn, handshake, saída, timeout) | encerrado | `CLOSED` (removida) | `→ FAILED` com causa |
| `stop` | `STOPPING → EXITED` (ou `KILLED` após a graça) | `CLOSING → CLOSED` | `STOPPING → STOPPED` (`CRASHED` se a árvore não pôde ser encerrada) |
| `stop` durante o start | encerrado pelo stop | `CLOSING → CLOSED` pelo start | `STOPPED`; o start responde `agent.state_conflict` |
| saída não pedida após `READY` | `CRASHED` (código ≠ 0) ou `EXITED` (0) | `LOST` | `→ CRASHED` com `runtime.exited_unexpectedly`, **mesmo com código 0** (não existe `COMPLETED`) |
| saída entre a Session abrir e o `READY` ser gravado | idem | `LOST` | `STARTING → CRASHED`; o start responde `runtime.exited_unexpectedly` |
| saída não pedida com stop já pedido | idem | `LOST` | o stop vence: `STOPPED` (o stop não espera uma Session `LOST`: quem a encerra pode ser a própria thread que chama) |

Fatos de uma Session antiga (saída, exit) são descartados pelo `session_id`. A causa (`AgentFailure {code, message ≤ 1024}`) é persistida em `agents.json` (`last_failure`, opcional, sem mudar `schema_version`), vale enquanto o Agent está `FAILED`/`CRASHED` e é limpa no próximo start. O payload de `agent.failed/crashed` leva `failure_code`.

## Saída e eventos

- `agent.output` **não** passa pelo Event Bus (Plan §18.7). Cada Agent tem um ring buffer de 256 KiB, com linhas de até 8 KiB cortadas com marcador, lido por cursor (`agent_output(id, after)` → `{lines, dropped}`). Ele sobrevive à Session, nunca é persistido e é descartado com o Agent.
- Eventos novos: `session.opened/closed/lost` (só Sessions que abriram anunciam `closed`) e `process.started/exited/crashed/killed`, com `correlation_id` do comando (o do start para fatos não pedidos).

## Shutdown

`RunningCore::shutdown`: `DRAINING` → `stop_running_agents` → `STOPPED`. O passo do meio fecha o registry a novas Sessions e cancela as que ainda abrem, para que o start as encerre em vez de ativá-las. Depois encerra a Session de cada Agent, **qualquer que seja o estado do Agent** (graça de 5 s cada, em sequência), e espera o registry esvaziar, inclusive Sessions sendo encerradas por um start, um stop ou uma saída. Por fim leva a `STOPPED` os Agents que moveu para `STOPPING`. A espera tem teto de 30 s; se ele estourar, o log registra `runtime.shutdown_incomplete` e o shutdown segue. Fora desse caso, depois do passo nenhum processo do runtime existe nem escreve no diretório de dados. Se o Cortex morrer, o `KILL_ON_JOB_CLOSE` encerra as árvores. A S5 (5.3) evolui este caminho com timeout global; o recovery no boot (Agents persistidos como `STARTING/READY/STOPPING` sem processo) também é da S5 (5.4): até lá, `stop` leva esse Agent a `STOPPED` e então ele pode ser iniciado.

## Limitações da concorrência

- Um subscriber roda dentro do comando que publicou o evento (ADR 0002 §3). Ele não pode parar o Agent cujo start está publicando: o stop esperaria por esse start (documentado em `subscribe_events`). Parar a partir de `session.lost` ou `process.*` é seguro.
- Uma falha de escrita no armazenamento ao gravar `STOPPED` deixa o Agent em `STOPPING`, que recusa start e stop, até o recovery de boot da S5 (5.4). Ao gravar `READY`, ela encerra a Session e o Agent fica `STARTING`, que ainda aceita stop.

## Catálogo de erros introduzido

Usuário: `runtime.invalid_config`, `validation.invalid_input`. Integração: `runtime.not_installed`, `runtime.start_failed`, `runtime.exited_unexpectedly`, `process.spawn_failed`, `process.job_failed`, `process.write_failed`, `process.kill_failed`. Interno: `agent.invalid_failure_cause`, `session.no_process`. Reutilizados: `agent.state_conflict` (inclusive stop durante o start e input fora de `READY`), `project.invalid_root` (pasta do Project removida), `core.not_ready` (start durante o shutdown).

## Como executar

```bash
cargo test --workspace --exclude cortex-desktop
```

```bash
cargo test -p cortex-bootstrap --test runtime -- --ignored --test-threads=1
```

O segundo comando usa o Claude Code instalado e logado. Ele custa um turno com `haiku` e mata um `claude.exe` de propósito.

# ADR 0006 — Terminal interativo real nos Agent Cards: modo por Agent, ConPTY no Process Manager e contrato aditivo de runtime

- **Status:** aceito (Sessão 5.1, validado na janela real em 2026-10-05; revisto em 2026-10-11 e em 2026-10-22, ver as revisões no fim)
- **Data:** 2026-10-05
- **Contexto:** a S5.1 (TODO 5.1; Plan §4.1, §10–12, §36–37, §47, §54.2, §57–59, §60, §65) pede, em cada Agent Card, a CLI/TUI real da Runtime Session: bytes em tempo real, input e resize, sem emulador artesanal e sem segunda execução do Agent. Este ADR registra a evidência que muda o desenho previsto, as decisões confirmadas com o usuário, o contrato (`AgentRuntime`, `ProcessPort`, Core e casos de uso), o ciclo de vida, a segurança e as limitações. Só Rust e `windows-sys` (com as features `Win32_System_Console` e `Win32_System_Pipes`): nenhum crate novo. A UI (`@xterm/xterm` e `@xterm/addon-fit`, dependências novas de npm) está em "UI (5.1.4 a 5.1.7)".

## Evidência: o alvo "mesmo Process com PTY e protocolo estruturado" é impossível

Verificado com o Claude Code 2.1.289 (`claude --help`):

- `--input-format` e `--output-format stream-json` só funcionam com `-p/--print` (headless, **sem TUI**). O adapter da S4 depende deles (ADR 0003).
- O modo interativo (padrão, sem `-p`) é a TUI e **não tem canal estruturado**: nada de `initialize`, eventos normalizados nem `SendToAgent` por JSON.
- O TODO 5.1.2 proíbe um segundo processo só para desenhar o terminal, e o 5.1.3 proíbe trocar o NDJSON por scraping da tela.

Logo, um mesmo Process não entrega, ao mesmo tempo, o protocolo `stream-json` e a TUI. O Plan §47.7 deixa o adapter escolher pipes ou pseudoconsole por runtime e exige que o Process Manager suporte os dois; é o que se faz aqui.

## Decisões (confirmadas com o usuário)

1. **Modo de interação por Agent.** `InteractionMode { structured, terminal }` (serde `snake_case`). `structured` (padrão) é o runtime NDJSON da S4 exatamente como era. `terminal` roda a TUI real num ConPTY, desenhada no Agent Card, com input e resize: um Process por Session, nenhuma segunda CLI. No modo terminal **não há console estruturado nem `send`**: o terminal do card é a interface. Estados, crash, limite de processos, recovery e shutdown seguem a S4/S5.
2. **Emulador no frontend:** `@xterm/xterm` + `@xterm/addon-fit` (npm novas, justificadas porque o TODO proíbe parser ANSI artesanal). O Core nunca interpreta os bytes.
3. **ConPTY direto com `windows-sys`**, mantendo as garantias da S5: processo criado suspenso, em Job Object próprio com kill-on-close, registro em `processes.json` gravado antes de retomar, e o mesmo waiter, fim da árvore, remoção do registro, eventos `process.*` e `observer.on_exit`.

## Contrato

### Agent

`Agent.interaction` (`InteractionMode`, `#[serde(default)]` = `structured`, sempre gravado; sem mudança de `schema_version`, como `last_failure`) é escolhido na criação (`AgentDraft`) e só muda pelo caminho de update existente (`AgentDefinitionUpdate.interaction`), portanto só **sem Session viva** (`agent.state_conflict` como o resto da definição). `create_agent` e `update_agent_config` recusam `terminal` num runtime sem a capacidade (`runtime.capability_missing`, usuário); `start` confere de novo.

### Runtime (`cortex_domain::runtime`), versão 1 inalterada (v2 desde o ADR 0009)

Aditivo, com padrão "não suportado", então nenhum adapter existente muda de versão:

- `AgentRuntime::capabilities() -> RuntimeCapabilities { interactive_terminal }` (método com padrão).
- `RuntimeStartRequest` ganha `interaction` e `terminal_size`.
- `RuntimeEvent::Terminal(Vec<u8>)`: bytes crus do console, em ordem, só para sessão terminal; uma sessão estruturada nunca os produz. A ordem do contrato vale: qualquer quantidade de `Output`/`Terminal`, depois **exatamente um** `Exited`, por último.
- `RuntimeSession::terminal() -> Option<&dyn RuntimeTerminal>` (padrão `None`) com `RuntimeTerminal { write(bytes), resize(size) }`.
- `RuntimeSession::send` numa sessão terminal responde `runtime.unsupported_in_terminal_mode` (usuário; remediação "Type in the agent terminal."), também no caso de uso `send_to_agent`.
- A suite `testing::runtime_contract` ganhou, **só para adapters que declaram a capacidade**: sessão terminal com bytes `Terminal` (nunca `Output`), `write` e `resize` que chegam ao processo (`RuntimeContractHarness::console_size`, e o console precisa ecoar o que recebe), `send` recusado, `stop` sem processo vivo e um único `Exited` por último, e o exit falho de uma sessão terminal. Roda para o `FakeRuntime` (há um `FakeRuntime::terminal_capable`) e para o `ClaudeCodeRuntime`.

### Process Manager (`ProcessPort`)

- `ProcessSpec.io: ProcessIo { Pipes, PseudoConsole(TerminalSize) }`. `Pipes` é tudo o que existia.
- `ProcessObserver::on_terminal_output(&[u8])` (obrigatório): pedaços crus de até 16 KiB, em ordem, **nunca divididos em linhas**, antes do exit; as fronteiras não significam nada (uma sequência VT ou um caractere UTF-8 podem ser partidos).
- `ProcessHandle::write_stdin` escreve na entrada do console (pode bloquear enquanto a CLI não lê; o Core limita cada escrita a 16 KiB). `ProcessHandle::resize_terminal` redimensiona o console; `process.not_a_terminal` (interno) num processo de pipes e `process.resize_failed` (integração) com o console fechado.
- `stop` continua em duas fases com `grace`: a primeira, para um terminal, é **fechar o pseudoconsole** (o host do console avisa o processo com `CTRL_CLOSE_EVENT`) enquanto o leitor continua drenando; depois da graça, `TerminateJobObject` na árvore. O `ClosePseudoConsole` pode bloquear até a saída ser drenada e o processo pode ignorá-lo, então roda numa thread própria (nunca na do leitor), e a graça continua valendo. Medido: um `cmd.exe` interativo encerra em cerca de 20 ms (`EXITED`, código `0xC000013A`); o Claude Code real sai dentro da graça de 5 s (`process.exited`).
- Estado do Process e eventos: idênticos. O waiter é um só: espera o handle do processo (`WaitForSingleObject`, `GetExitCodeProcess`), encerra o que restou no job, **fecha o console** (o que encerra a saída), junta o leitor, espera o job esvaziar, remove o registro, publica `process.*`, chama `on_exit` e libera `stop`.

### Implementação ConPTY (`pty.rs`, só Windows; fora do Windows compila com stubs como o módulo do job)

`CreatePipe` ×2 (64 KiB, não herdáveis) e `CreatePseudoConsole`; os lados do host do console são fechados logo depois (o host os duplica), então a saída termina quando o console fecha. O processo nasce com `STARTUPINFOEXW` (`PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`), `EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT`, sem `CREATE_NO_WINDOW`, `bInheritHandles = FALSE` e **handles padrão explicitamente inválidos** (`STARTF_USESTDHANDLES`): a CLI recebe só o console e nunca os handles padrão redirecionados do Cortex (um executor de testes, um serviço); coberto por teste sob `cargo test`, onde eles são redirecionados. Depois: `AssignProcessToJobObject`, identidade (`GetProcessTimes` e caminho da imagem, como no recovery) e registro gravado, `ResumeThread` e só então `process.started`. A linha de comando é montada com a regra do MSVCRT (executável e argumentos com espaços, aspas e barras invertidas; testada). O ambiente é herdado sem filtro (ADR 0003). Todo handle fecha em todo caminho (`OwnedHandle`; a lista de atributos tem `Drop`). Em falha, o leitor fecha antes do console, para o fechamento nunca esperar saída que ninguém lê.

### Core

- `SessionRegistry`: a entrada da Session conhece o `InteractionMode` e o último tamanho do console (inicial 80×24, até a UI medir e redimensionar). Cada Agent tem o `TerminalBuffer` da sua **última** Session terminal: anel de 1 MiB de bytes com offsets monotônicos (`dropped` conta o que o leitor perdeu), alimentado por `record_terminal(agent, session, bytes)`, **cercado pela Session** (bytes tardios de uma Session antiga são ignorados). Como a saída estruturada, o buffer sobrevive à Session (o leitor ainda pega o fim) e é trocado pela Session seguinte; `forget_output` o descarta com o Agent. Nada é persistido.
- `read_terminal(agent, session, after, max_bytes, wait) -> TerminalSlice { data, next, dropped, ended }`: devolve na hora se há bytes; senão espera numa `Condvar` até `wait`, sem segurar outro lock, e acorda quando chegam bytes ou a Session é removida (`finish`/`discard`). `ended` significa que a Session acabou **e** `next` é o fim: nada mais virá (uma Session só `CLOSING` ainda pode imprimir, então o leitor continua). Uma Session que não é a última do Agent é `ended` sem dados, nunca erro: o leitor atrasado para em silêncio e nada vaza.
- Casos de uso em `CortexApi` (`run_use_case`, um `correlation_id` cada):

| Caso de uso | Acesso | Regra |
| --- | --- | --- |
| `agent_terminal(agent_id)` | leitura | a Session terminal `ACTIVE` do Agent e seu tamanho; `None` se estruturado ou sem Session `ACTIVE` |
| `read_terminal(agent_id, session_id, after)` | leitura | até 64 KiB por chamada, espera de 250 ms; Agent estruturado: `terminal.session_mismatch` |
| `write_terminal(agent_id, session_id, input)` | escrita | 1 a 16 KiB (bytes) de UTF-8, controles inclusos; senão `validation.invalid_input` |
| `resize_terminal(agent_id, session_id, cols, rows)` | escrita | 20–400 × 5–200, senão `validation.invalid_terminal_size`; lembra o tamanho para `agent_terminal` |

  **Fail closed** em `write` e `resize`, nesta ordem, sem escrever nada: Agent estruturado → `terminal.session_mismatch`; Agent fora de `READY` → `agent.state_conflict`; `session_id` diferente da Session terminal `ACTIVE` atual (de outra Session, de outro Agent, já encerrada e substituída) → `terminal.session_mismatch`. Não existe API de shell: a única porta é o `RuntimeTerminal` da Session, preso ao processo dela.
- `send_to_agent` num Agent terminal: `runtime.unsupported_in_terminal_mode`. `agent_output` fica vazio no modo terminal.

### Semântica de saída no modo terminal (decisão desta sessão)

Uma saída com **código 0** de uma Session terminal `ACTIVE`, sem ninguém ter pedido, é o usuário encerrando a CLI no próprio terminal (por exemplo `/exit`): a Session vai `CLOSING → CLOSED` (não `LOST`) e o Agent `READY → STOPPING → STOPPED` com a razão `session ended from the terminal`, sem `last_failure`. Uma saída com código diferente de 0 ou desconhecido segue `CRASHED` com `runtime.exited_unexpectedly`, como na S4. O modo estruturado não muda (saída 0 não pedida continua `CRASHED`).

Implementação (`SessionRegistry::claim_ended`): quem recebe o exit toma a Session `ACTIVE → CLOSING` (como `begin_close`, sem esperar ninguém), move o Agent com `request_stop`, finaliza a Session e grava `STOPPED`. Um stop do usuário ou do shutdown que chegou antes **ganha** e decide o fim; o exit não espera: o stop que perdeu a Session espera justamente a conclusão do relato desse exit, então esperar de volta seria deadlock. Mantidas as cercas da S5: a transição só vale enquanto a Session é a atual, e o slot de processo sai com a entrada da Session.

### Adapter Claude Code (modo terminal)

`capabilities().interactive_terminal = true`. O mesmo `claude.exe` resolvido, **sem `-p` e sem flags `stream-json`**, só `[--model M]` da config (a mesma validação), diretório do projeto, `ProcessIo::PseudoConsole(terminal_size)`. Prontidão = o **primeiro byte** impresso pelo console, limitada pelo `READY_TIMEOUT` do Core; saída antes disso é `runtime.start_failed` com o código. Os bytes viram `RuntimeEvent::Terminal` (entregues antes de a Session ficar pronta), `terminal()` expõe `write` e `resize` sobre o `ProcessHandle`, `stop` é `ProcessHandle::stop(5 s)`. **Permissões e o diálogo de confiança do workspace são da própria CLI, respondidos pelo usuário no terminal** (`--permission-prompts` só vale com `-p`). Um executável `.cmd`/`.bat` é recusado no pseudoconsole (`CreateProcessW` o rodaria pelo `cmd.exe`, cujos metacaracteres o quoting MSVC não neutraliza; achado da revisão), coerente com a recusa do shim `.cmd` do ADR 0003. O modo estruturado é byte a byte o da S4 (os testes de regressão da S4/S5 seguem passando).

## Segurança e limites

- Cada comando e leitura nomeia Agent **e** Session e o Core valida a posse antes de tocar no processo; Session fechada, substituída ou de outro Agent não escreve nem mostra nada.
- Limites: escrita de 16 KiB; leitura de 64 KiB e 250 ms; buffer de 1 MiB por Agent com perda observável (`dropped`); chunks de 16 KiB; pipes de 64 KiB; tamanhos validados antes de chegar ao console. Backpressure natural: se o Core demorar a consumir, o leitor bloqueia, o console enche e a CLI espera; o Core só copia bytes sob um lock curto.
- Os bytes não vão para logs, eventos nem disco, e o Core não os interpreta (a UI não os trata como HTML). Os eventos `session.*` e `process.*` não mudam.
- O ambiente e a pasta de trabalho são os do modo estruturado; nada de shell fora do runtime.

## Ordem de locks

Inalterada: `AgentManager.mutation` → `SessionRegistry.state` → `ProcessSlots`. A `Condvar` do terminal espera sobre `state` (liberando-o enquanto espera) e nada é chamado sob ele; `claim_ended` e `record_terminal` só mexem na própria entrada. O `request_stop` do exit terminal roda fora do lock do registro, como o caminho de crash.

## Catálogo de erros introduzido

Usuário: `validation.invalid_terminal_size`, `terminal.session_mismatch`, `runtime.unsupported_in_terminal_mode`, `runtime.capability_missing` (também interno quando uma Session terminal `ACTIVE` não oferece terminal: quebra do contrato). Integração: `process.resize_failed`. Interno: `process.not_a_terminal`. Reutilizados: `validation.invalid_input`, `agent.state_conflict`, `runtime.start_failed`, `runtime.exited_unexpectedly`, `process.spawn_failed`, `process.job_failed`, `process.record_failed`, `process.write_failed`. Log novo: `runtime.stop_not_recorded` (o fim a partir do terminal não pôde ser gravado).

## Limitações

- **Só Windows** (ConPTY); fora dele o Process Manager recusa o lançamento do terminal e compila com stubs. Só o adapter Claude Code declara a capacidade (até a revisão de 2026-10-22, que a estende ao Codex e ao OpenCode 2).
- **A prontidão é o primeiro byte do console, não o primeiro desenho da TUI:** o host do console emite o quadro inicial (modos, limpeza de tela, título) assim que a CLI se anexa. Pronto significa "o console está ligado e imprimindo"; na prática o `runtime.start_failed` com código quase nunca ocorre (a revisão mediu: o preâmbulo do console sempre chega antes). Uma CLI que cai logo depois vira `CRASHED` (depois de `READY`) ou falha de start com `runtime.exited_unexpectedly` (antes de a Session abrir), e **a mensagem agora traz o motivo com o código de saída**. A remediação depende do modo (`InteractionMode::exit_remediation`): no modo terminal ela aponta o terminal do card (que guarda a última tela, ver UI) e, se a Session nunca abriu, pede para rodar a linha de comando do runtime num terminal próprio, porque esse terminal nunca foi mostrado.
- Sem console estruturado, sem `send` e sem `agent_output` no modo terminal: nenhum evento normalizado da CLI; a fonte de verdade da conversa é a tela.
- O diálogo de confiança e as permissões da CLI aparecem no terminal e só o usuário os responde (o modo `-p` nega por padrão; aqui não há esse atalho).
- O histórico é o buffer de 1 MiB por Agent (a UI mantém o scrollback do emulador): não há transcript persistente.
- O tamanho inicial é 80×24 e a UI redimensiona ao anexar; entre o start e o primeiro resize a CLI desenha nesse tamanho.
- Um `write_terminal` pode bloquear enquanto a CLI não lê a entrada (pipe cheio); o stop não depende dele.
- Um `ClosePseudoConsole` que o SO nunca conclua deixaria uma thread de fechamento viva; a graça e o fim do job continuam valendo e liberam o console.
- O ambiente é herdado sem filtro (ADR 0003).

## UI (5.1.4 a 5.1.7)

O host Tauri liga os casos de uso acima a quatro commands e o React desenha um terminal xterm por Agent Card em modo `terminal`, sempre preso ao `agent_id` e à Session `ACTIVE` que `agent_terminal` devolveu. O Agent estruturado não muda: o slot do terminal na frente do card continua sendo o mini-terminal da saída estruturada (ADR 0005) e o console, o do ADR 0004.

### Dependências e CSP

- **npm novas, só estas:** `@xterm/xterm` 6.0.0 e `@xterm/addon-fit` 0.11.0 (versões exatas no `package-lock.json`). O TODO 5.1.4 proíbe parser ANSI, máquina de cursor ou renderer artesanais: o emulador interpreta e desenha, o React só liga ciclo de vida, foco, resize e transporte. Renderer DOM do xterm; o addon WebGL seria uma terceira dependência e não é necessário.
- **Nenhum crate novo no host.** O JSON não carrega bytes crus (uma sequência VT ou um caractere UTF-8 pode ser partido na fronteira de uma fatia), então `TerminalSliceDto.data` é base64 (RFC 4648, com padding), codificado por uma função de uma dúzia de linhas em `dto.rs`, testada com os vetores do RFC: nenhum crate `base64` está no grafo de runtime do host (o do Tauri é de build), e uma dependência custaria mais que as linhas.
- **CSP: `style-src 'self' 'unsafe-inline'` (decisão desta sessão, a confirmar pelo usuário).** O renderer DOM do xterm cria elementos `<style>` em tempo de execução (cores, fonte, cursor, barra de rolagem), e o CSP anterior (`default-src 'self'`) os bloqueia. Medido no Edge/Chromium headless, com uma página servida com cada CSP e o `lib/xterm.js` do pacote: sob `default-src 'self'` as três folhas de estilo do xterm ficam sem `sheet` e a linha sai com a fonte padrão (16 px em vez dos 11 px pedidos); acrescentando `style-src 'self' 'unsafe-inline'` as três têm regras e a fonte é a pedida. O CSP ficou `default-src 'self'; style-src 'self' 'unsafe-inline'; connect-src ipc: http://ipc.localhost`. Só afrouxa **estilos**: `script-src` continua `'self'` (herdado de `default-src`), e o HTML do Vite não tem `<style>` em linha, então o Tauri não injeta nonce (que anularia o `'unsafe-inline'`).

### Contrato IPC (acréscimo ao ADR 0004)

Mesmas regras do ADR 0004 (campos `snake_case`, `invoke` com `agentId`/`sessionId`, falha = `ErrorDto`, com o Core que não subiu todos rejeitam com o `startup_error`, `spawn_blocking` via `CoreState::call`).

| Command | Argumentos (`invoke`) | Resultado |
| --- | --- | --- |
| `agent_terminal` | `{ agentId }` | `{ session_id, cols, rows }` ou `null` (estruturado, ou sem Session terminal `ACTIVE`) |
| `read_terminal` | `{ agentId, sessionId, after: number\|null }` | `{ data: string /* base64 */, next, dropped, ended }` |
| `write_terminal` | `{ agentId, sessionId, data: string }` | `null` |
| `resize_terminal` | `{ agentId, sessionId, cols, rows }` | `null` |
| `update_agent_config` (revisão de 2026-10-11) | `{ agentId, request: { interaction } }` | `AgentDto` |

`AgentDto` ganha `interaction: "structured" | "terminal"` (o host o escreve com um `match` próprio, não pela serialização do Domain). O request de `create_agent` aceita `interaction`; ausente vale `structured` (`#[serde(default)]`), então um chamador anterior continua válido; um valor desconhecido é rejeitado. Os erros são os do Core (tabela do ADR), sem tradução. `read_terminal` é um *long poll* de até 250 ms numa thread de bloqueio: a UI mantém **uma** leitura em voo por terminal.

### UI

- `state/terminalLink.ts` (`TerminalLink`, sem React nem xterm): **um vínculo = um emulador + uma Session de um Agent**. Faz a leitura (uma chamada por vez, do cursor `next`; `dropped > 0` vira uma linha dim no emulador; base64 inválido é falha de leitura), a fila de entrada, o resize e o `close()`. Depois do `close()` o vínculo está morto: **todo resultado que chega é descartado** (cerca por geração) e nunca fala por outra Session.
- `components/TerminalView.tsx`: o emulador do card, no mesmo box do mini-terminal do design. Ligado ao Agent por `AgentsProvider.terminal` (os quatro commands; não passam pelo reducer). Cores e fonte vêm dos tokens (`--bg`, `--text`, cursor `--primary-hover`, seleção `--primary`, `--font-mono` 11 px), scrollback de 1000 linhas; a fonte é carregada (`document.fonts.load`) **antes** de criar o emulador, porque o xterm mede as células ao abrir. Bytes só entram no emulador (`term.write(Uint8Array)`), nunca em `innerHTML`.
- **Anexar:** só com o Agent `READY` e `agent_terminal` devolvendo uma Session. A chave do efeito é `(agent_id, updated_at enquanto READY)`: um restart pode passar pelos outros estados sem a UI vê-los (o snapshot é READY antes e depois), e o `updated_at` novo ainda reanexa. Cada anexo `reset()` o emulador, o põe no tamanho da Session e ajusta ao box na hora.
- **Desanexar:** Session diferente (restart), `ended` do Core, desmontar o card ou falha de leitura fecham o vínculo e invalidam o que estava em voo. **Sair de `READY` não fecha na hora:** o vínculo para de enviar entrada e resize e continua lendo até o Core dizer `ended` (no máximo `FINAL_READS` = 8 leituras longas, cada uma limitada pelo Core), para a última tela, que costuma dizer por que a CLI parou, ficar visível (achado da revisão). A tela termina com uma linha dim `Session ended.`; a próxima Session a limpa. Desde a revisão de 2026-10-11, a tela também fica inerte (sem entrada, sem foco e sem cursor) assim que o drain começa. O emulador e seus listeners são descartados **uma vez**, ao desmontar (também sob StrictMode).
- **Janela oculta:** a leitura pausa (`visibilitychange`) e continua do mesmo cursor; o buffer de 1 MiB do Core cobre a pausa, e o que ele perder aparece como `dropped`.
- **Entrada:** `term.onData` junta o que vem no mesmo `requestAnimationFrame`, divide em pedaços de no máximo 16 KiB de UTF-8 (sem partir um caractere) e envia em ordem, **uma chamada por vez**; o que se digita durante uma chamada espera por ela. Depois do `close()` nada é enviado: uma tecla digitada com a Session encerrada não alcança a seguinte.
- **Resize:** `ResizeObserver` no box → `FitAddon.proposeDimensions()` → tamanho inteiro limitado a 20–400 × 5–200 → o emulador recebe na hora e o Core, depois de 150 ms de silêncio (o primeiro, ao anexar, sem espera), só se mudou, uma chamada por vez (o que chega durante uma chamada vira o último tamanho, enviado depois dela). Um box sem tamanho (largura ou altura 0) ou uma medida não finita é ignorada: um card escondido não encolhe o console para o mínimo.
- **Teclado e foco:** `keydown` no terminal não sobe (nenhum atalho do card ou do app o vê); clicar no slot foca o emulador.
- **Estados do slot** (texto no lugar do emulador, `role="status"`): sem vínculo e não rodando, `Start the agent to open its terminal.`; `STARTING`, `Starting…` (cobre a tela de uma Session anterior); `STOPPING` sem vínculo, `Stopping…`; `READY` antes de `agent_terminal` responder, `Opening the terminal…`; `READY` com `agent_terminal` `null`, `No terminal session.`. Um erro de `agent_terminal`, leitura, escrita ou resize aparece numa linha `role="alert"` no pé do slot (mensagem, código e a remediação no `title`).
- **Console do Agent em modo terminal:** mantém estado e Start/Stop/Restart; no lugar da saída, `This agent runs in terminal mode: use the terminal in its card.`; o campo de instrução e o `Send` ficam desabilitados com esse texto no `title`; o console não lê `agent_output` desse Agent (o mini-terminal também não, porque não é desenhado).
- **Add agent:** um `Interaction` (Structured, Terminal; padrão Structured) abaixo de Runtime, com uma dica por modo, enviado como `interaction`. **Verso do card:** linha `interaction` com o modo.

### Limitações da UI

- O vínculo vive com o card: sair da tela Agents (ou um filtro da busca que o esconda) desmonta o card e o emulador, e o retorno reanexa e **reproduz** o buffer de 1 MiB do Core (a TUI se reconstrói se os bytes estão completos; senão há a linha `dropped`). O scrollback de 1000 linhas do emulador não sobrevive a isso.
- Os bytes de uma Session que nunca abriu (a CLI caiu antes de `READY`) não são mostrados: a UI só anexa a uma Session `ACTIVE`; o erro de start traz o motivo e o código.
- **O terminal tem o tamanho do slot do card do design** (no E2E, 43×12 a 45×12 num card de ~320 px): a TUI do Claude Code funciona, mas apertada. Alargar a janela alarga os cards e o console; um modo expandido do terminal seria uma mudança de layout fora do design aprovado e fica para decisão futura.
- O emulador consome o `Tab` (o foco não sai do terminal pelo teclado) e `Ctrl+C` vai para a CLI como em qualquer terminal; não há atalho de cópia próprio.
- Só os pesos 400 e 500 do JetBrains Mono estão empacotados: o negrito da TUI é sintetizado pelo navegador.
- Até o primeiro ajuste a CLI desenha em 80×24 (tamanho inicial do Core); o `fit` ao anexar a corrige em seguida.

## Validação

`cargo test --workspace`: unidade de `TerminalSize` e `TerminalBuffer`, do registro (offsets, perda, cerca de Session, acordar leitor, espera limitada, `claim_ended`), dos casos de uso (posse, fail closed, limites de payload e de tamanho, exit 0 → `STOPPED`, exit ≠ 0 → `CRASHED`, corrida stop × exit, recusa por capacidade, limite, shutdown, recovery) e a suite de contrato para `FakeRuntime` e `ClaudeCodeRuntime`; no Process Manager, testes com `cmd.exe` de verdade num ConPTY (saída chega, `echo` ecoa, `resize` para 100×30 e `mode con` informa 100 colunas, parada graciosa e forçada sem processo nem registro, exit espontâneo depois do último byte, caminho com espaços, falhas de lançamento) e o quoting da linha de comando; no bootstrap, um runtime de teste sobre o Process Manager de produção dirige `start → read → write → resize → stop` e o `exit` digitado pela API, e o shutdown com um terminal vivo. O teste `#[ignore]` com a TUI real (`cargo test -p cortex-bootstrap --test runtime -- --ignored real_claude_code_terminal`) a inicia numa pasta temporária, espera o primeiro desenho, redimensiona e a encerra, **sem digitar prompt algum** (nenhuma chamada ao modelo).

Host (`cargo test -p cortex-desktop`): o JSON de `AgentDto.interaction`, do `TerminalSliceDto` (vetores do RFC 4648 e bytes que não são texto) e do `NewAgent` (padrão `structured`, `terminal`, valor desconhecido rejeitado); os quatro commands recusam o Agent sem Session viva com o erro do Core e rejeitam com o `startup_error` quando o Core não subiu; e (Windows) um Agent em modo terminal sobre um `cmd.exe` de verdade, configurado como executável do runtime: `start`, `agent_terminal`, `write_terminal` (a saída de um `echo` chega pelo ConPTY, pelo Core e pelo DTO), `resize_terminal`, `stop` sem processo remanescente.

UI (`npm test`, Vitest com `@xterm/xterm` e o addon de ajuste trocados por `vi.mock`, porque o jsdom não tem canvas): `terminalView.test.tsx` cobre bytes que chegam ao emulador como `Uint8Array` e nunca como HTML (inclusive uma sequência e um caractere partidos entre fatias), tema, fonte e tamanho, anexo só com `READY`, uma leitura por vez e o cursor, `dropped`, base64 inválido, fim da Session, saída de `READY`, resultado tardio de uma Session antiga depois de um restart, restart que passa despercebido, pausa com a janela oculta, descarte único (inclusive StrictMode), entrada juntada por quadro, em ordem e sem paralelismo, o corte de 16 KiB sem partir caracteres, dois cards isolados, teclado que não sobe, resize com debounce, limites, só quando muda e ignorando box sem tamanho, o console em modo terminal, o modo no verso do card e o estruturado inalterado; `addAgentDialog.test.tsx` cobre o `Interaction`; `tauriClient.test.ts`, os quatro commands.

## Como executar

```bash
cargo test --workspace
```

```bash
cargo test -p cortex-infrastructure --test processes
```

O segundo comando (Windows) lança `cmd.exe`, `ping.exe` e `findstr.exe` de verdade, inclusive em pseudoconsole, e encerra tudo o que lança.

```bash
cd apps/desktop/ui && npm ci && npm test && npm run build
```

O terceiro comando roda os testes da UI; o build é necessário para compilar o host (`frontendDist`).

## Revisão de 2026-10-11 (prompt "S9: Embedded Agent Terminal")

O prompt pediu o terminal real nos Agent Cards, que é o que este ADR entregou. Antes de qualquer mudança, o estado foi conferido no código e no ambiente:

- **Claude Code 2.1.296:** `--input-format`/`--output-format stream-json` continuam só com `-p`, então a evidência acima vale e o modo por Agent continua.
- **S7 (ADR 0009) e S8 (ADR 0011) não regrediram o terminal:**
  - O contrato v2 declara `interactive_terminal`, e a suite de contrato roda o grupo terminal para o Claude Code e para o fake.
  - Um Agent terminal fica fora das Tasks: `task.agent_not_eligible`, `waiting.no_eligible_agent` e a guarda de `bind_execution`.
  - `send` e `interrupt` são recusados num Agent terminal com `runtime.unsupported_in_terminal_mode`.

Decisões confirmadas com o usuário:

1. **Trocar o modo de um Agent existente pela UI.**
   - **Host:** o command novo `update_agent_config` (`{ agentId, request: { interaction } }` → `AgentDto`) chama o caso de uso que já existia, sem regra própria. `interaction` é obrigatório, e um valor desconhecido é rejeitado.
   - **Regras do Core (inalteradas):** com Session viva, `agent.state_conflict`; `terminal` num runtime sem a capacidade, `runtime.capability_missing`.
   - **UI:** o `Edit` do verso do card, antes inerte, abre o diálogo `Edit agent`.
     - O diálogo mostra o nome só para leitura e o `Interaction` com as dicas do Add agent.
     - `Terminal` fica desabilitado se o runtime não declara `interactive_terminal`.
     - O erro do Core aparece no próprio diálogo.
     - O `Edit` só fica habilitado em `CREATED/STOPPED/FAILED/CRASHED`; nos outros estados, fica desabilitado com o `title` `Stop the agent to edit it.`.
   - Na criação, o padrão continua `structured`.
2. **Estados honestos.**
   - A linha da frente do card termina com o modo (`READY · Claude Code · proj · terminal`).
   - O mini-terminal estruturado só desenha o prompt `$` com cursor em `STARTING/READY/BUSY`; antes desenhava sempre.
   - A tela de uma Session terminal encerrada não aceita entrada (`disableStdin`) e perde o foco. Um clique nela também não a foca. Isso começa assim que o Agent sai de `READY`, durante o drain (achado da revisão).
   - Essa tela não mostra cursor: a nota `Session ended.` termina com `ESC[?25l`, e o `reset()` da Session seguinte o devolve.
3. **Tamanho:** o terminal continua no slot do card (cerca de 43×12), por decisão do usuário. Nenhum modo expandido foi feito.

Testes acrescentados:

- **Core:** um runtime falso com as capacidades do Claude Code (terminal, input, interrupt, fim de turno) e, sobre ele:
  - uma Task atribuída a um Agent terminal é recusada;
  - uma Task sem atribuição não vai para o Agent terminal, e um Agent estruturado do mesmo runtime a executa;
  - `interrupt` e `send` são recusados;
  - os bytes do terminal não publicam evento.
- **Domain:** `bind_execution` recusa uma Session terminal.
- **Infra:** stop de um ConPTY que inunda a saída, com graça de 300 ms e com graça zero: retorna dentro do limite, sem processo nem registro, com um único exit depois do último byte.
- **Host:** troca de modo e volta; `runtime.capability_missing` no Codex; modo ausente ou desconhecido rejeitado; `startup_error`.
- **UI:** diálogo `Edit agent`, prompt só ao vivo, modo na linha da frente, emulador encerrado sem entrada e sem cursor.

Validação desta revisão:

- `cargo test` (sem o binário `codex` do bootstrap, por causa do falso positivo do antivírus): 698 testes, 0 falhas.
- Clippy `-D warnings` e Vitest (358 testes): sem falhas.
- Testes ignorados com o Claude Code real: TUI e kill externo.
- E2E na janela real com o Claude Code:
  - criar o Agent estruturado e trocá-lo para terminal pelo `Edit`;
  - a TUI real no card;
  - `Edit` bloqueado com o Agent `READY`;
  - `/exit` → `STOPPED`, com a tela encerrada sem cursor;
  - voltar para estruturado, com o `$` só ao vivo;
  - nenhum processo restante e shutdown limpo.

Pendências conhecidas, fora do escopo pedido:

- Cada `read/write/resize_terminal` lê o `agents.json`, porque o repositório não tem cache: cerca de 4 leituras por segundo por terminal ocioso.
- A paleta ANSI de 16 cores do xterm não vem dos tokens do design.
- Cards `READY` fora da área visível continuam lendo.
- O CSP `style-src 'unsafe-inline'` ainda aguarda a confirmação do usuário.

## Revisão de 2026-10-22: terminal no Codex e no OpenCode

O pedido: o modo terminal nos três runtimes, antes de a sprint de orquestração seguir (S07).

### Evidência

Sondado pelo próprio Process Manager (ConPTY de 43×12 e de 80×24), sem digitar nada, portanto sem chamada a modelo:

- **Codex 0.162.1.**
  - `codex --no-daemon` desenha em cerca de 50 ms (`OpenAI Codex (v0.162.1)` e o campo de entrada).
  - Fechar o console **não** o encerra: o stop só terminou por força, depois de cerca de 9 s (`Killed`).
  - Dois Ctrl+C (`\x03\x03`) o encerram sozinho, com código 0, em menos de 3 s.
  - Sem `--no-daemon`, a TUI usa o servidor de fundo compartilhado (`--help`: "Run without the shared background server"), que sobreviveria à Session.
- **OpenCode 2.0.31.**
  - `opencode --standalone` desenha em cerca de 50 ms. O servidor privado é um processo filho, portanto fica no Job Object da Session.
  - Fechar o console o encerra com código 0, em 0,3 a 0,8 s, sem processo restante.
  - Sem `--standalone`, a TUI usa o serviço de fundo, que sobrevive a quem o iniciou.
  - A TUI não tem flag de modelo. O `model` em `OPENCODE_CONFIG_CONTENT` é obedecido: o modelo pedido aparece na tela.
- **OpenCode 1** (`opencode-ai`, 1.19.4 no npm, o pacote que o setup do Cortex instala) não está nesta máquina e não foi sondado.

### Decisões (confirmadas com o usuário)

1. **Permissões: a CLI pergunta, o usuário responde no terminal**, como no Claude Code.
   - Codex: nenhuma flag de sandbox ou de aprovação. Vale a config do próprio Codex, que por padrão pergunta antes de sair do sandbox do workspace.
   - OpenCode: mantém as regras `ask` do Cortex (edição, comando, web fetch) no `OPENCODE_CONFIG_CONTENT`, porque por padrão ele não pergunta nada. A TUI pergunta e o usuário responde.
2. **OpenCode 1 é recusado no modo terminal.** O start falha antes de lançar qualquer processo, com `runtime.unsupported_version` (usuário) e a remediação "instale o OpenCode 2 (`npm install -g @opencode/cli`) ou volte ao modo estruturado". A capacidade é do runtime, então a UI oferece `Terminal` também para um OpenCode 1; é o start que recusa.

### Implementação

- **Sessão terminal compartilhada** (`cortex_domain::runtime::terminal_session`, nova). `start_terminal(processes, spec, TerminalCli, events)` é a sessão que antes vivia dentro do adapter Claude Code:
  - pronta no primeiro byte do console;
  - uma saída antes disso é `runtime.start_failed` (`<CLI> exited during startup (exit code N)`), com a remediação do adapter;
  - os bytes viram `Terminal`, e um único `Exited` vem por último;
  - `write` e `resize` vão ao `ProcessHandle`;
  - `send` e `interrupt` respondem `runtime.unsupported_in_terminal_mode`;
  - `stop`, sem teclas de saída, é `ProcessHandle::stop(graça)` (fecha o console). Com teclas (`TerminalCli.quit`), as digita, espera a saída até a graça e então chama `stop` com graça zero.

  Cada adapter só monta a linha de comando, o ambiente e o seu `TerminalCli` (nome, remediação, teclas, graça).
- **Claude Code:** o comportamento não muda (mesmas mensagens, mesma graça de 5 s), agora sobre a sessão compartilhada. A sessão estruturada perdeu os desvios de terminal.
- **Codex:** declara `interactive_terminal`.
  - Comando: `codex --no-daemon [--model M] [-c developer_instructions=<índice das skills>]`, na raiz do projeto.
  - Sem `exec`, `--json`, `--sandbox` nem a checagem de login: a própria TUI cuida do login.
  - Teclas de saída `\x03\x03`, graça de 5 s.
  - A estratégia continua `PerTurn`, que é a do modo estruturado; a sessão terminal tem um processo só.
- **OpenCode:** declara `interactive_terminal`, só para o OpenCode 2.
  - Comando: `opencode --standalone`, com `OPENCODE_CONFIG_CONTENT` levando `model`, as skills e as regras.
  - Fechar o console basta: sem teclas, graça de 5 s.
- **Core e UI:** nenhuma mudança. A validação (`runtime.capability_missing`) e a opção `Terminal` da UI (Add agent, Edit agent) já seguem a capacidade declarada.

### Testes

- **Domain:** a sessão compartilhada.
  - pronta no primeiro byte, com os bytes no sink;
  - a saída antes de desenhar, com o código;
  - o stop sem teclas;
  - o stop com teclas, tanto quando a CLI sai quanto quando as ignora.
- **Adapters:** Codex e OpenCode passam pelo grupo terminal da suite de contrato. O harness do OpenCode agora usa o layout do OpenCode 2; o modo estruturado do OpenCode 1 continua coberto pelos testes de unidade. Por runtime:
  - a linha de comando e o console;
  - o exit antes de desenhar (`a_terminal_that_exits_before_drawing_fails_the_start_with_its_exit_code`);
  - digitar, redimensionar e parar (o Codex com os dois Ctrl+C);
  - o OpenCode 1 recusado sem lançar nada.
- **Host:**
  - O teste com um `cmd.exe` de verdade num ConPTY (`start → agent_terminal → write → resize → stop`, sem processo restante) agora roda para os três runtimes. Para o OpenCode, uma cópia do `cmd.exe` fica no layout do npm do OpenCode 2. O `cmd.exe` ignora os Ctrl+C do Codex, então esse stop passa pelo fim forçado depois da graça.
  - `update_agent_config` passa Codex e OpenCode para `terminal`. O teste antigo usava o Codex como "runtime sem terminal"; a recusa continua coberta no Core.
- **Real** (`#[ignore]`, nada digitado): `real_codex_terminal_…` e `real_opencode_terminal_…`, ao lado do do Claude Code em `tests/runtime.rs`. Não ficam em `tests/codex.rs` porque o antivírus desta máquina põe aquele binário em quarentena. Os três desenham, aceitam o resize, recusam `send` e param com `process.exited` (saída própria, não morte), sem processo restante.

### Limitações

- O OpenCode 1 não tem modo terminal no Cortex.
- Codex: se a TUI não sair com os dois Ctrl+C (um diálogo aberto, um turno rodando), o stop espera a graça de 5 s e encerra a árvore à força.
- No modo terminal do Codex, a config do usuário decide sandbox e aprovação; o Cortex não impõe o read-only do modo estruturado.
- O terminal continua no slot do card (cerca de 43×12). As TUIs do Codex e do OpenCode desenham nesse tamanho, apertadas.

### Validação

- `cargo test --workspace --exclude cortex-bootstrap`: 994 testes, 0 falhas. `cargo test -p cortex-bootstrap` com `--lib` e todos os `--test` menos o `codex` (antivírus): 122 testes, 0 falhas.
- `cargo clippy --workspace --all-targets -- -D warnings`: sem avisos.
- Reais, com nada digitado: `cargo test -p cortex-bootstrap --test runtime -- --ignored terminal` passou para os três (Claude Code, Codex 0.162.1, OpenCode 2.0.31).
- Não feito: E2E na janela real com Codex e OpenCode. A UI não mudou; ela só segue a capacidade declarada.

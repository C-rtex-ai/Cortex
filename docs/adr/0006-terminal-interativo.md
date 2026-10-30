# ADR 0006 — Terminal interativo real nos Agent Cards: modo por Agent, ConPTY no Process Manager e contrato aditivo de runtime

- **Status:** aceito (Sessão 5.1, validado na janela real em 2026-10-05; revisto em 2026-10-11, ver "Revisão de 2026-10-11"; ampliado em 2026-10-22 para Codex e OpenCode, ver "Revisão de 2026-10-22")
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

- **Só Windows** (ConPTY); fora dele o Process Manager recusa o lançamento do terminal e compila com stubs. Só o adapter Claude Code declarava a capacidade; Codex e OpenCode a declaram desde a "Revisão de 2026-10-22".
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

## Revisão de 2026-10-22 (modo terminal para Codex e OpenCode)

O modo terminal passa a existir nos três runtimes. Nenhum CLI precisou ser `Unsupported`: os dois rodam a TUI num pseudoconsole. Core e UI não mudaram de regra, porque já decidiam pela capacidade declarada (`ensure_terminal_capable`, `runtimeHasTerminal`); o que mudou foram os adapters.

### Evidência (sonda sem credenciais e sem turno de modelo)

Os CLIs foram iniciados num pty de 43×12 (o tamanho do slot do card), sem entrada e sem login, e mortos depois de alguns segundos. A sonda rodou num pty de Linux, **não** num ConPTY: o que ela prova é a linha de comando, o desenho e o ciclo de vida do processo, não o comportamento do pseudoconsole do Windows (ver "Limitações").

| CLI | Versões | TUI | Primeiro byte | Tamanho 43×12 |
| --- | --- | --- | --- | --- |
| Codex | 0.160.0, 0.163.0 | `codex [OPTIONS]` sem subcomando | 0,05 s | desenha (`>_ OpenAI Codex`, prompt, atalhos) |
| OpenCode 1 | 1.19.4 | `opencode [project]` (padrão) | 0,78 s | desenha a tela inteira |
| OpenCode 2 | 2.1.3 | `opencode` sem subcomando | 0,17 s | desenha a tela inteira |

**Achado que muda o desenho: a TUI de dois deles é só cliente de um servidor em segundo plano que sobrevive a ela.** Medido, matando a TUI e olhando os processos:

- **Codex** (0.160.0 e 0.163.0) liga a TUI a um `codex app-server --listen unix` compartilhado, que continuou vivo depois da TUI morrer. `--no-daemon` ("Run without the shared background server") a roda sem esse servidor, e nada ficou vivo.
- **OpenCode 2** imprime `Starting background server...` e deixa um `opencode serve --service` vivo. `--standalone` ("Run with a private server instead of the background service") não deixa nada. O OpenCode 1 embute o servidor na TUI e não deixou processo.

Um servidor desses roda o trabalho do agente **fora** da árvore que o Cortex possui, encerra no `stop` e registra em `processes.json` (ADR 0019, Job Object com kill-on-close): parar o Agent deixaria o trabalho rodando e o recovery não o enxergaria. Por isso o adapter passa `--no-daemon` (Codex) e `--standalone` (OpenCode 2) sempre. Custo: o agente não compartilha servidor nem sessões com as outras janelas do mesmo CLI.

### Decisão (confirmada com o usuário)

**Permissões no modo terminal.** Codex usa o sandbox e os pedidos de aprovação do próprio CLI, respondidos pelo usuário no terminal, como o Claude Code (decisão 1 acima): o adapter não passa `--sandbox` nem `--ask-for-approval`. O OpenCode, cujo padrão edita arquivos **sem perguntar**, recebe a política que o adapter estruturado já usava (`edit`, `bash` e `webfetch` em `ask`): lá o adapter recusa cada pedido, aqui o usuário o responde na TUI. As alternativas descartadas foram deixar os padrões dos CLIs (o OpenCode ficaria sem nenhum portão humano) e forçar somente leitura nos dois (a TUI não conseguiria alterar arquivos nem quando o usuário quisesse).
### Decisão técnica: uma sessão terminal compartilhada

Pedido: reaproveitar o pseudoconsole e a sessão terminal, sem duplicar por adapter. O que o Claude Code fazia dentro do adapter (prontidão no primeiro byte, razão do exit antes de desenhar, `write` e `resize` pelo `ProcessHandle`, `stop`, recusa de `send` e `interrupt`) foi movido para `cortex_domain::terminal_session` (`start_terminal_session`, `TerminalCli`). Cada adapter monta só o que é do seu CLI (executável, argumentos, ambiente) e entrega o `ProcessSpec`; o `io` é sempre `PseudoConsole(terminal_size)`, o que a função impõe. O Claude Code foi migrado para ela (suas mensagens e seus testes não mudaram), então há uma implementação, não três. Mensagens de falha: `<CLI> exited during startup (exit code N)` e `<CLI> did not draw its terminal within N s`, com a remediação do CLI (`TerminalCli.remediation`).

### Linhas de comando (modo terminal)

| Runtime | Executável e argumentos | Ambiente |
| --- | --- | --- |
| Claude Code | `claude [--model M]` (inalterado) | o da requisição |
| Codex | `codex --no-daemon [--model M] [-c developer_instructions=<índice das skills>]` | o da requisição |
| OpenCode 1 | `opencode [--model M]` | `OPENCODE_PERMISSION` (`ask`) e, com skills, `OPENCODE_CONFIG_CONTENT` com `instructions` |
| OpenCode 2 | `opencode --standalone` | `OPENCODE_CONFIG_CONTENT` com `permission` (`ask`), `instructions` (skills) e, se houver, `model` |

- O processo roda na raiz do Projeto (`working_dir`); nenhum dos três recebe `--cd`/`--cwd`.
- O Codex em terminal não faz `codex login status`: a TUI pede o login ela mesma, e a prontidão é o primeiro byte, como no Claude Code. Sem `exec`, sem `--json`, sem `--sandbox`.
- O OpenCode 2 não tem `--model` na TUI; `model` entra na configuração, que ele lê como `{providerID, model}` (verificado com `debug config`). A geração continua vindo do layout npm do executável (`Generation::of`).
- Uma entrada de config que não seja `model` continua recusada (`runtime.invalid_config`) antes de lançar qualquer coisa; um `OPENCODE_CONFIG_CONTENT` que não seja objeto JSON recusa a partida do OpenCode 2, como no modo estruturado.
- As capacidades: `interactive_terminal` agora é declarado também por `codex` e `opencode`. O Codex continua `ProcessStrategy::PerTurn` nas sessões estruturadas; uma sessão terminal é um processo só, e a suite de contrato exige exatamente isso (`serves_a_terminal_session_from_start_to_stop`).

### Testes

- **Domain:** `terminal_session` (8): console do tamanho pedido seja qual for o `io` do spec, falha de lançamento, pronto no primeiro byte com os bytes crus e em ordem, console mudo (timeout), exit antes de desenhar com o código, `write`/`resize`/`send`/`interrupt`, `stop` idempotente com um único `Exited` por último, queda depois de desenhar. O `FakeProcessPort` ganhou o console (desenha, repete o que recebe, guarda o tamanho, `crash_latest`) para os adapters não terem um console falso cada um.
- **Adapters:** a suite de contrato roda o grupo terminal para os três (`serves_a_terminal_session_from_start_to_stop` e a queda), e cada adapter cobre linha de comando, tamanho do console, skills e ambiente, primeiro byte, exit antes de desenhar, `write`/`resize`/`stop`, recusa de `send` e `interrupt`, config inválida e executável ausente (Codex 47→55 testes, OpenCode 63→73, Claude Code 48 sem mudança).
- **Host:** `every_shipped_runtime_takes_the_terminal_mode_at_creation_and_on_update` substitui a recusa no Codex; a recusa do Core num runtime sem a capacidade continua testada em `cortex-application`, onde um runtime sem ela pode ser registrado.
- **UI:** os fixtures de Codex e OpenCode passam a declarar o terminal; a lógica "runtime sem terminal" é testada com um runtime sintético; novos testes escolhem Terminal para Codex e OpenCode no Add agent e no Edit agent.
- **Reais, opt-in (`--ignored`), sem turno de modelo:** `real_codex_terminal_…` e `real_opencode_terminal_…` em `cortex-bootstrap/tests/runtime.rs` (desenha, redimensiona, recusa `send`, para, sem processo restante). **Não foram executados** na sessão que os escreveu (ver abaixo).

### Limitações e o que falta verificar

- **O ConPTY do Windows não foi exercitado com Codex e OpenCode.** A sessão que fez esta revisão rodou em Linux; as sondas usaram um pty, e os testes de adapter e de Core usam o Process Manager falso. Falta, na máquina com os CLIs, rodar `cargo test -p cortex-bootstrap --test runtime -- --ignored real_codex_terminal real_opencode_terminal` e conferir à mão que, depois do `stop`, não sobra `codex.exe` nem `opencode.exe` do Cortex (um `codex app-server` ou `opencode serve --service` vivo indicaria que a flag não foi respeitada), além de abrir a TUI de cada um num card de ~43×12.
- A linha de comando foi verificada nas versões acima. Uma versão de Codex sem `--no-daemon`, ou de OpenCode 2 sem `--standalone`, recusaria a flag e a sessão cairia em `CRASHED` com `runtime.exited_unexpectedly`; o motivo estaria na última tela do card.
- A TUI do OpenCode 2 não aceita `--model`: um Agent com `model` só funciona porque a configuração é lida do ambiente; se uma versão futura deixar de ler `OPENCODE_CONFIG_CONTENT`, o modelo e as regras de permissão se perdem juntos (o adapter estruturado depende do mesmo caminho).
- O que vale para a TUI em ~43×12 vale para os três: apertada. Nenhum modo expandido foi feito.
- O trabalho do agente no modo terminal continua fora das Tasks e do Orchestrator (ADR 0006, decisão 1).

## Revisão de 2026-10-30: a pergunta de confiança da pasta (QA-001, WIT-18)

`READY` de um Agent em modo terminal continua significando "o terminal está vivo", não "o CLI aceita instruções". Num projeto nunca confiado, o Claude Code pergunta antes se confia na pasta, e um texto digitado no console responderia a pergunta. O adapter do Claude Code agora observa os bytes do terminal (`trust_prompt.rs`: sequências ANSI removidas, palavras normalizadas, janela de 4 KiB) e reporta `RuntimeEvent::TerminalPrompt(TrustFolder)` a cada vez que o CLI desenha a pergunta. O `SessionRegistry` guarda a pergunta até o usuário teclar Enter ou Esc no terminal (as setas só mudam a escolha) ou a sessão acabar, e publica `agent.terminal_prompt`. O `AgentDto` ganha `terminal_prompt`; o card diz "Waiting for you in the terminal: trust this folder?" e o console não aceita instrução até lá. A detecção depende do texto do CLI ("trust this folder" / "trust the files in this folder"): uma versão que o mude deixa de ser avisada, sem quebrar o resto.

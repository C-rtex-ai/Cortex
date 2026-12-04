# ADR 0005 — Controle básico: ciclo de vida idempotente, limite de processos, shutdown, recovery e contrato de runtime

- **Status:** aceito (Sessão 5)
- **Data:** 2026-10-04
- **Contexto:** a S5 (TODO S5; Plan §7.3, §9.2, §10.3, §12.6–12.8, §13.3–13.5, §18.2, §31, §46.2–46.4, §51.2, §51.10–51.11, §60) transforma o protótipo da S4 em um controlador: start/stop/restart idempotentes, limite de processos ligado à Session, shutdown em paralelo com prazo global, recovery mínimo no boot e um contrato de runtime versionado para os próximos adapters. Nenhuma tecnologia nova: só Rust e dependências que o workspace já tinha (`windows-sys` ganhou apenas funções das features já habilitadas; `cortex-application` passou a depender também de `serde_json` para montar o payload dos eventos `core.*`). A UI (TODO 5.6) está na seção "UI (5.6)" abaixo.

## Decisões

### 1. Start, stop e restart idempotentes e serializados por Agent

O `AgentManager` troca o caminho genérico `request_transition` por dois comandos explícitos, cada um decidido **sob o lock de mutação** (Plan §46.2: dono único, serialização por entidade, check-then-act atômico):

| Estado do Agent | `start` | `stop` | `restart` |
| --- | --- | --- | --- |
| `CREATED`, `STOPPED`, `FAILED`, `CRASHED` | admite (item 2) e vai a `STARTING` | `Ok(snapshot)`, sem evento | caminho do `start` |
| `STARTING` | `Ok(snapshot)` na hora, sem esperar, sem Session nova | `STOPPING`, encerra a Session; o start em curso responde `agent.state_conflict` (inalterado) | caminho do `stop`, depois o do `start` |
| `READY` | `Ok(snapshot)` | `STOPPING → STOPPED` (`CRASHED` se a árvore não pôde ser encerrada) | caminho do `stop`, depois o do `start`: Session e Process novos, mesmo `agent_id` e config |
| `STOPPING` | `agent.state_conflict` | `Ok(snapshot)` na hora (`STOPPING`): **não** transiciona, não espera e não decide o estado final | `agent.state_conflict` |

`send` fora de `READY` continua `agent.state_conflict`. Só quem moveu o Agent para `STOPPING` decide `STOPPED` ou `CRASHED` (`finish_stop`). O `restart` é um caso de uso (`Access::Write`, um `correlation_id`; motivo `restart requested` nos eventos); se o stop falha, devolve o erro dele. Ele não segura o slot entre as duas metades: outro start pode ocupá-lo e o restart então responde `resource.limit_reached` com o Agent `STOPPED`.

**Fatos de um start são cercados pela Session dele.** As transições que o próprio start aplica (`STARTING → READY` e `STARTING → FAILED`) usam `AgentManager::transition_if`, cuja condição roda sob o lock de mutação: o Agent ainda `STARTING` **e** a Session desse start ainda registrada (`SessionRegistry::is_current`). Como Sessions só abrem sob esse mesmo lock (`request_start`), nenhuma Session nova aparece entre a checagem e a gravação. Sem isso, um start interrompido por um stop podia marcar `FAILED` (ou `READY`) o start seguinte (por exemplo, a segunda metade de um `restart`), deixando um processo vivo e um slot preso sem dono alcançável (achado da revisão adversarial). No caminho de falha, o start também passa a aplicar `FAILED` **antes** de encerrar a Session: enquanto ela está registrada, nenhum outro start a substitui. Uma saída do processo entre o handshake e a ativação da Session (o `ProcessExit` chega com a Session ainda `OPENING`, quando o start é o dono) fica registrada na entrada, e `activate` recusa com `runtime.exited_unexpectedly`: o start segue o caminho de falha (`FAILED` com a causa) em vez de gravar `READY` para um runtime morto.

`start_agent` mantém um atalho barato e não atômico (`STARTING/READY` → snapshot) **antes** das validações (runtime registrado, projeto, pasta), para que repetir o start de um Agent que roda nunca falhe por elas; `request_start` confere de novo, atomicamente. `request_start(agent_id, reason, correlation_id, admit)` chama `admit` só nos estados que podem ir a `STARTING` e só depois aplica a transição; se `admit` falha, o Agent fica como estava; se gravar `STARTING` falha depois de `admit`, a Application descarta a Session aberta. `admit` roda sob o lock: não pode bloquear nem chamar de volta o `AgentManager`.

### 2. `max_active_processes`: reserva ligada à Session

- Config: `resources.max_active_processes` (padrão **6**, faixa 1–32, validada na carga como `config.invalid` citando o campo; `deny_unknown_fields`).
- `ProcessSlots` (Domain, `resource.rs`) conta os slots atrás de um `Mutex`; `request(correlation_id)` devolve um `ProcessReservation` que libera o slot **uma única vez, no `Drop`**. Recusa: `resource.limit_reached` (usuário), com `in_use/limit` na mensagem e a remediação "Stop another agent, or raise resources.max_active_processes in config.json.". Sem fila: ela é da S16.
- `SessionRegistry::open` confere a regra "no máximo uma Session por Agent" e reserva o slot **na mesma seção crítica**; a reserva mora na entrada da Session, então todo caminho que a remove (falha de start, stop, crash seguido de `finish`, shutdown) libera o slot. Um slot = uma árvore de processos do runtime (principal e descendentes).
- Como o `open` roda dentro de `request_start`, um start duplicado nunca pede slot, e um start recusado deixa o Agent `CREATED/STOPPED/FAILED/CRASHED` como estava (Plan §51.2). Nenhum evento `resource.*` na V1.0: o erro e o log `api.command_failed` carregam a recusa.
- **Limitação documentada:** se a árvore não pôde ser encerrada (`process.kill_failed`, Agent `CRASHED`), o slot é liberado junto com a Session, embora o processo possa estar vivo.

### 3. Shutdown (evolução do mecanismo existente)

`DRAINING → stop_running_agents → STOPPED` continua sendo o único caminho. `stop_running_agents`: `stop_accepting`; `request_stop` de cada Agent com Session (lembra os que **este** shutdown moveu); `begin_close` em sequência; depois as paradas bloqueantes (`runtime.stop` das Sessions `ACTIVE` e as dos starts em curso, que o corta) rodam **em paralelo**, uma thread cada, com resultado por canal. N Agents levam cerca de uma graça (5 s), não N. Um prazo global de 30 s cobre a espera pelas paradas e `wait_until_empty`. `finish_stop` só roda para os Agents que o shutdown moveu e cuja própria parada reportou; os que ainda têm Session no prazo ficam `STOPPING` e saem no log `runtime.shutdown_incomplete` com seus ids (o recovery do próximo boot os repara). Uma thread de parada que passe do prazo não segura lock e não bloqueia o `STOPPED`. Duas fases por processo continuam dentro do `runtime.stop`: fechar stdin, 5 s de graça, `TerminateJobObject` na árvore.

`begin_close` de uma Session já `CLOSING` (o shutdown cancelou o `OPENING`) passa a devolver o runtime anexado: sem isso, um start travado no handshake só terminaria no prazo de 60 s.

### 4. Recovery mínimo no boot (Plan §31.2: Process → Session → Agent)

- **Registro antes do efeito.** O `LocalProcesses` grava um registro por processo lançado no registro `processes` (`processes.json`, coleção `{"processes":[…]}`, `schema_version` 1, escrita atômica pelo `StoragePort`, um escritor por vez): `process_id`, `session_id`, `agent_id`, `pid`, `os_created` (criação do processo pelo SO, `GetProcessTimes`, ticks de 100 ns), `executable` (caminho absoluto da imagem) e `started_at`. O job adota em dois passos: `assign`, gravar, `resume`. Se a gravação falha, o processo suspenso é encerrado e o spawn responde `process.record_failed`. O waiter remove o registro quando a árvore acabou (um aviso se a remoção falha; um registro velho é inofensivo, porque o recovery valida a identidade).
- **O "marker" do Plan é este registro com PID + criação + executável**, não uma variável de ambiente: o ambiente é herdado sem filtro (ADR 0003) e um filho reutilizaria o marker.
- **Reconciliação** (`ProcessPort::reconcile_orphans`, só no boot, antes de qualquer spawn): para cada registro abre o PID com consulta, terminação e sincronização; só é órfão do Cortex se está vivo **e** a criação confere **e** a imagem confere (sem diferenciar maiúsculas e separadores). Então encerra a árvore (descendentes pelo PID do pai, aceitos só se criados depois do pai, o que um PID de pai reutilizado não satisfaz; os handles ficam abertos, e um PID não é reutilizado enquanto um handle existe, então o que se validou é o que se termina), espera (limitado), publica `process.orphan_detected {process_id, pid, agent_id, session_id}` e registra no log. Morto ou identidade diferente (PID reutilizado) nunca é tocado: o registro é descartado. Nunca por nome. No fim grava a coleção vazia; um segundo recovery não encontra nada. Um órfão que não pôde ser encerrado é registrado em `process.orphan_not_ended` e o registro fica para o próximo boot; o Cortex sobe mesmo assim. Um `processes.json` ilegível é `storage.corrupt_record` com remediação acionável e **interrompe o boot**: nada é adivinhado.
- **Application:** `CortexApi::recover(correlation_id)` só aceita a fase `STARTING` (I-L4: antes de qualquer comando) e roda: reconciliação de processos; todo Agent persistido como `STARTING/READY/STOPPING` vai a `CRASHED` (`transition_from`) com `recovery.cortex_restart` ("Cortex ended while the agent was `<ESTADO>` and its runtime process did not survive"); os recursos começam vazios (nenhuma Session sobrevive: são voláteis e não retomáveis na V1.0); publica `core.recovery_completed {agents_crashed, orphans_terminated, process_records_dropped}` e registra `recovery.completed`. É idempotente. O composition root a chama antes de `READY`; uma falha é erro de startup, com o que foi adquirido liberado.
- Consulta nova: `CortexApi::list_processes()` (`Access::Read`) devolve os `ProcessSnapshot` vivos do Process Manager (`process_id`, `pid`, `parent_pid` = o PID do Cortex, `command` limitado, dono, estado, `started_at`). Memória não é medida (CPU/RAM são da S16/S24): a UI mostra "—".

### 5. Contrato `AgentRuntime` mínimo, versão 1

`RUNTIME_CONTRACT_VERSION = 1`; `AgentRuntime::contract_version()` é obrigatório, então cada adapter declara o que implementa. O contrato (documentado nos docs do módulo `runtime`) é o ponto de extensão da S7:

- `start` valida a config, lança pela `ProcessPort` e retorna quando o processo existe; falha não deixa processo.
- `wait_ready` só retorna `Ok` com a prova de prontidão.
- `send` depois do fim da Session é erro estruturado.
- `stop` é idempotente: cooperativo, depois a árvore inteira à força; devolve como o processo terminou, sempre o mesmo.
- Eventos: `Output*` e **exatamente um** `Exited`, por último; o sink não pode parar a Session que reporta.
- Toda string de CLI fica no adapter. `health` fica de fora: não tem consumidor antes da S7 (7.5).

O composition root registra só adapters com `contract_version == RUNTIME_CONTRACT_VERSION`; os outros são pulados com o log `runtime.contract_unsupported` e o Core sobe (I-L5). A suite `cortex_domain::testing::runtime_contract` verifica versão, `start → wait_ready → send → stop` sem processo vivo, `stop` duplo com a mesma saída, `send` depois do stop, start que falha sem processo, e saída anormal não pedida (um `Exited` `CRASHED`, o último, nada depois). Ela roda contra o `FakeRuntime` e contra o `ClaudeCodeRuntime` (sobre uma `ProcessPort` falsa que responde ao `initialize`); um adapter novo implementa `RuntimeContractHarness` e chama `run`. O adapter da S4 a satisfaz sem mudança no Core.

### 6. Catálogo básico de eventos da V1.0

`event_types` reúne, como constantes únicas, todo tipo `agent.*`, `session.*`, `process.*` e `core.*` que o Core emite (nomes do Plan §18.2), incluindo os novos `core.ready` (fase `READY`), `core.shutdown_started` (fase `DRAINING`), `core.recovery_completed` e `process.orphan_detected`. Os eventos `core.*` do ciclo de vida são publicados **depois** de soltar o lock de admissão (um subscriber pode chamar a API). Sem versionamento formal. `update_agent_config` continua **sem evento**: o catálogo do Plan não tem `agent.updated`; isso fecha o ponto em aberto do ADR 0002.

## O que supera do ADR 0003

Onde o Plan define o comportamento (§7.3, §10.3, §31.2, §51.2), o ADR 0003 cede:

- "Start/stop do usuário em conflito = `agent.state_conflict`" vale agora só para start e restart em `STOPPING`, start interrompido por stop e `send` fora de `READY` (item 1).
- Shutdown "graça de 5 s cada, em sequência": agora em paralelo, com prazo global de 30 s (item 3).
- "Até o recovery (5.4), `stop` leva esse Agent a `STOPPED`": o recovery leva os Agents persistidos como `STARTING/READY/STOPPING` a `CRASHED` com causa (item 4), e `stop` num Agent em `STOPPING` devolve o estado atual em vez de recusar. Um Agent em `STOPPING` ainda recusa `start`.
- "Saída entre a Session abrir e o `READY` ser gravado": continua `CRASHED`; a saída **antes** da Session abrir (depois do handshake) agora também é tratada, como falha de start (item 1).
- A hora de criação do SO, "que vem com o recovery (5.4)", e a persistência de Process, que estava fora do escopo da S4, existem agora como o registro `processes` (item 4).
- O contrato mínimo `AgentRuntime { runtime_id, start }` ganhou `contract_version` (item 5); limite de processos e restart, fora do escopo da S4, são os itens 2 e 1.

## Ordem de locks

`AgentManager.mutation` → `SessionRegistry.state` → `ProcessSlots`. A caixa de saída de eventos vem depois do lock do dono. O lock de escrita de `processes.json` é uma folha: nada é chamado sob ele. Nenhum lock é segurado durante chamada a adapter ou processo; o `admit` do `request_start` e a condição do `transition_if` rodam sob `mutation` e só abrem ou consultam a Session.

## Catálogo de erros introduzido

Usuário: `resource.limit_reached`. Integração: `process.record_failed`, `recovery.cortex_restart` (causa persistida em `Agent.last_failure`); reutilizado: `runtime.exited_unexpectedly` (saída entre o handshake e a abertura da Session). Interno: `recovery.invalid_phase` (`recover` fora de `STARTING`). Reutilizados: `agent.state_conflict` (start/restart em `STOPPING`), `storage.corrupt_record` (com remediação própria para `processes.json`), `config.invalid`. Registros de log novos: `runtime.contract_unsupported`, `recovery.completed`, `process.orphan_terminated`, `process.record_dropped`, `process.orphan_not_ended`, `process.record_not_removed`.

## Limitações

- Sem fila de admissão (S16) e sem evento `resource.*`: a recusa é só o erro e o log.
- Memória (e CPU) não são medidas; o `ProcessSnapshot` não tem esses campos.
- O slot é liberado junto com a Session mesmo quando o processo não pôde ser encerrado, e o restart não preserva o slot entre as duas metades.
- Um Agent preso em `STOPPING` por falha de gravação do `STOPPED` (ou por shutdown que passou do prazo) recusa start e restart até o recovery do próximo boot, que o leva a `CRASHED`; o stop o devolve como está.
- O `stop` que encontra o Agent em `STOPPING` devolve `STOPPING` na hora; o estado final chega por evento, como no start duplicado (decisão do usuário para o start, aplicada por simetria ao stop).
- O `KILL_ON_JOB_CLOSE` (ADR 0003) faz o SO encerrar as árvores quando o Cortex morre; órfãos reais são raros (falha ao encerrar o job, processo desfeito do job) e o recovery cobre o resto.
- Fora do Windows o Process Manager não controla árvores (como na S4); o recovery compila, mas não encerra nada.

## Revisão de 2026-11-27 (CORE EVOLUTION, sessão 1; WIT-53)

Três falhas no ciclo `start`/`stop`, cada uma com teste em `cortex-application/src/runtime/tests.rs`:

1. **Panic do adapter** ao abrir ou encerrar a Session escapava do caso de uso. A entrada nunca saía do registry: o Agent ficava preso em `STARTING` ou `STOPPING`, o slot ficava tomado e o stop seguinte esperava sem fim. Agora a chamada falha como um erro, `runtime.adapter_panicked` (interno), e a Session é encerrada. É a mesma regra que o despacho já aplicava a `send` e `set_model`.
2. **Stop que interrompe um start** e não consegue encerrar o processo respondia `STOPPED`. Se a limpeza do start também falha, o Agent vai a `CRASHED` com a causa antes de a Session sair.
3. **Espera sem prazo:** `wait_until_finished` não tinha limite. Agora o stop espera no máximo 30 s (o mesmo prazo do shutdown). Passado o prazo, o Agent vai a `CRASHED` com `runtime.stop_timed_out` (integração). A Session e o slot continuam do start, que os libera quando termina; até lá um novo start responde `agent.state_conflict`.

Janela conhecida e não alterada: entre `ACTIVE → LOST` e o `finish` do tratamento da saída, um stop concorrente responde `STOPPED` com a entrada ainda registrada, e um start imediato recebe `agent.state_conflict`. Esperar ali pode travar a própria thread que reporta a saída.

## Mudança de configuração

`config.json` ganha `resources.max_active_processes` (padrão 6). O arquivo existente sem a seção continua válido; o padrão é gravado só quando o arquivo é criado.

## UI (5.6)

Host Tauri (`apps/desktop/src-tauri`) e UI React (`apps/desktop/ui`), sobre o contrato do ADR 0004. O host continua sem regra de negócio: cada command novo é uma chamada de `CortexApi` em `spawn_blocking` mais a conversão em DTO. Uma só mudança fora de `apps/desktop`: `cortex-application` passou a reexportar `ProcessId`, `SessionId`, `ProcessOwner` e `Timestamp`, tipos dos campos do `ProcessSnapshot` que ele já reexportava, para que o host (que só pode depender da Application) monte um `ProcessSnapshot` no teste do DTO.

### Contrato IPC acrescentado

| Command | Argumentos (`invoke`) | Resultado |
| --- | --- | --- |
| `restart_agent` | `{ agentId }` | `AgentDto`; como `start_agent`, só retorna em `READY` ou falha (até 60 s) |
| `list_processes` | — | `ProcessDto[]`, o mais antigo primeiro |

```text
ProcessDto { process_id, pid, parent_pid, command,
             owner: { agent_id, session_id }, kind: "runtime",
             state: "CREATED"|"STARTING"|"RUNNING"|"STOPPING"|"EXITED"|"CRASHED"|"KILLED"|"LOST",
             started_at /* RFC 3339 */, memory_bytes: number|null }
```

`kind` tem um único valor porque todo Process pertence a uma Session de runtime (Plan §12.4). `memory_bytes` é sempre `null`: o Core não mede memória (S16/S24) e a UI mostra "—". `parent_pid` é o PID do Cortex. Um teste do host fixa o JSON.

A ponte de eventos também encaminha `process.started`, `process.exited`, `process.crashed` e `process.killed` (payload `{process_id, session_id, agent_id, pid, exit_code?}`), para a tabela e o `pid` se atualizarem por evento. `process.orphan_detected` e `core.*` continuam fora: acontecem no boot e no shutdown, sem janela que os mostre. Os commands do app não precisam de permissão em `capabilities/default.json` (só os dos plugins precisam), que não mudou.

### Ações (Plan §37.2)

| Ação | Habilitada quando |
| --- | --- |
| Start | `CREATED`, `STOPPED`, `FAILED`, `CRASHED` |
| Stop | `STARTING`, `READY` |
| Restart | `READY`, `STOPPED`, `FAILED`, `CRASHED` |
| Enviar | `READY` |

O Restart fica de fora de `CREATED` (há o Start), de `STARTING` (já há um start em andamento, que o Stop cancela) e de `STOPPING` (o Core responde `agent.state_conflict`). Os botões dependem só do estado que o Core informou e ficam desabilitados enquanto há um comando do Agent em voo; o Stop é a exceção, como no ADR 0004: continua disponível durante um start ou restart que trava, que é como se o interrompe. Aparecem no cabeçalho do console (Start, Stop, Restart) e no verso do card (Pause, Start, Stop, Restart, Edit; Pause e Edit ficam desabilitados com `title="Not available yet"`, são do S7+). Um clique no verso não seleciona o card.

O erro de um comando, inclusive `resource.limit_reached` na metade de start do restart, aparece com a mensagem, a remediação, o código e o `correlation_id` do Core, sem pilha e sem sucesso simulado: no console, se o Agent está selecionado, e no verso do card enquanto ele está aberto (o clique ali não seleciona o card, então o console pode estar em outro Agent). O estado exibido continua sendo o último snapshot do Core (num restart recusado pelo limite, `STOPPED`).

### `pid` e Processes

- Um `ProcessesProvider` guarda a última resposta de `list_processes`. Lê ao montar, a cada `process.*` e `agent.state_changed` e ao abrir a tela Processes (e pelo botão `Refresh`, a ação primária do design); nunca há duas leituras ao mesmo tempo e os eventos que chegam durante uma viram uma única leitura seguinte. Sem polling. É uma segunda assinatura do evento, ao lado da dos Agents.
- O `pid` do verso do card é o do Process cujo `owner.agent_id` é o Agent; "—" quando não há.
- A sidebar habilita `Processes`. A tela segue o design: título e contagem, filtro por PID, comando ou dono, tabela `PID, PPID, Command, Owner, Kind, Started, Memory` (grade `64 64 minmax(150px,1fr) 150 90 90 80`, 780px de colunas no mínimo, cabeçalho sticky de 26px, linhas de 28px em mono 11px). O dono é o nome do Agent com o id curto; `Started` é a hora local (o instante original no `title`); `Memory` é "—" até o Core medir. Estados vazios: `No processes running.` e `No processes match the filter.`. Nenhuma linha simulada. O painel direito (Orchestrator por padrão, com a aba Console do Agent selecionado; ADR 0004, decisão 3) aparece nas duas telas, e o filtro de cada tela é só dela (zera ao trocar de tela, como no design).

### Mini-terminal do card

A frente do card mostra as últimas 9 linhas da saída estruturada do Agent (a mesma que o console mostra, pelo mesmo cursor de `agent_output` e o mesmo estado: sem segundo mecanismo), mais o prompt `$` com o cursor `#3B7055` inerte: não há entrada no card, ela continua no console. Só texto (nunca HTML). É o placeholder do terminal PTY real do S5.1, que o substitui. Desde a revisão de 2026-10-11 do ADR 0006, o prompt só aparece com o Agent `STARTING/READY/BUSY`, para um card parado não parecer um terminal ativo. A leitura só acontece com o Agent em `STARTING/READY/STOPPING` e a janela visível, no máximo cerca de uma vez por segundo por card vivo (os cards vivos são limitados por `max_active_processes`), mais uma leitura final quando ele sai desses estados; um Agent criado, parado, falho ou caído não é lido pelo card (o console o lê com a aba Console aberta). `useAgentOutput` ganhou o intervalo e `readWhenIdle` como parâmetros. Com a aba Console aberta, o Agent selecionado e vivo é lido pelo console (500 ms) e pelo card (1 s): as leituras de um Agent nunca se sobrepõem e o cursor é um só, então a saída não se repete.

### Diferenças em relação a `Cortex.dc.html`

- O card tem 300px de altura, como no design (eram 192px sem o mini-terminal). Falta a linha de tarefa e a barra `step n/m` (S7+), e as linhas do mini-terminal não têm a hora do design (a saída do Core não tem carimbo).
- O verso também tem `Start`, que o design não tem, porque o TODO 5.6 pede Start/Stop/Restart no verso.
- "Valor ausente" é "—", como no resto da UI.

### Validação

Vitest (Testing Library) sobre o `FakeCore`: ações por estado, Restart com sucesso e recusado por `resource.limit_reached` (mensagem e remediação), botões do verso, `pid`, mini-terminal, tabela, filtro, estados vazios, refresh por evento e navegação. No host: o JSON do `ProcessDto`, `restart_agent`, `list_processes` e o encaminhamento dos eventos. `npm run typecheck`, `npm test`, `npm run build`, `cargo test -p cortex-desktop` e `cargo build -p cortex-desktop`.

## Como executar

```bash
cargo test --workspace --exclude cortex-desktop
```

```bash
cargo test -p cortex-infrastructure --test processes
```

O segundo comando (Windows) lança `cmd.exe`, `ping.exe` e `findstr.exe` de verdade, inclusive fora de um job para simular o órfão de um Cortex que caiu, e encerra tudo o que lança. `cargo test -p cortex-bootstrap --test control` inclui o shutdown com dois Agents sobre processos reais (um runtime de teste que lança `ping` pelo Process Manager de produção): nenhum PID sobra, `processes.json` fica vazio e as duas paradas se sobrepõem. Os testes que usam o Claude Code instalado continuam `#[ignore]` (ADR 0003).

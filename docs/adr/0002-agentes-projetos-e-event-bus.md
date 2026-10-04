# ADR 0002 — Projects, Agents e Event Bus mínimo

- **Status:** aceito (Sessão 3)
- **Data:** 2026-10-04
- **Contexto:** a Sessão 3 cria o domínio de Project e Agent (CRUD persistente, máquina de estados, Agent Manager) e o Event Bus em memória (TODO S3; Plan §4, §8, §9.1–9.2, §18, §30.3). Nenhuma tecnologia nova foi adicionada: tudo usa Rust, `serde` e as portas da Sessão 1 (ADR 0001).

## Decisões

### 1. O Agent Manager vive no Domain e é o único dono do estado do Agent

- `AgentManager` (`cortex-domain`) cria, atualiza a definição, remove e **transiciona** Agents. `Agent` é um snapshot imutável (campos privados, só getters); os métodos que produzem um novo estado ou uma nova definição são `pub(crate)`, então nenhum outro crate consegue atribuir `state = X` (Plan §9.1.1, I-A11). Um `Agent` desserializado de um registro não é um caminho para mutação: só o manager grava.
- Tipos validados na borda (`DisplayName`, `RuntimeId`, `AgentConfig`) tornam valores inválidos irrepresentáveis; o mesmo `try_from` valida a desserialização. Os tipos de domínio derivam `Serialize/Deserialize`, o que acopla o formato do registro ao domínio; mudanças de campo passam por `schema_version` e migração (S17).
- Validações que precisam de I/O (projeto existe, runtime registrado, diretório existe) ficam nos casos de uso da Application, iguais para qualquer superfície (Plan §6.2).
- O manager não lê nem grava Session/Process: o Agent não tem esses campos (§8.1).

Máquina de estados do Agent (subconjunto V1.0 de §9.2; `BUSY`/`BLOCKED` ficam para a V2): `CREATED→STARTING`; `STARTING→READY|FAILED|CRASHED|STOPPING`; `READY→STOPPING|FAILED|CRASHED`; `STOPPING→STOPPED|CRASHED`; `STOPPED→STARTING`; `FAILED→STARTING`; `CRASHED→STARTING`. Qualquer outra (inclusive para o mesmo estado) é `InvalidStateTransition`; o estado, `updated_at` e os eventos não mudam. `has_live_session()` (STARTING/READY/STOPPING) governa `update_agent_config` e `remove_agent` (I-A4/I-A5).

### 2. Persistência: um registro de coleção por agregado

- `projects.json` e `agents.json` (`{"projects":[…]}` / `{"agents":[…]}`), via `StoragePort` (escrita atômica + `schema_version`, ADR 0001 §3). Cada escrita lê a coleção inteira, altera e regrava sob um `Mutex` do repositório; a ordem de criação é preservada.
- **Por quê:** a `StoragePort` não lista nem apaga chaves; uma coleção evita ampliá-la só para isso e dá consistência entre os Agents numa única escrita atômica. A V1.0 tem dezenas de Agents, não milhares.
- **Trade-off:** regrava tudo a cada transição; um registro corrompido torna a coleção inteira ilegível (`storage.corrupt_record`, com a chave e o caminho serde) e **nunca é sobrescrito** por uma escrita posterior. Quando a S17 trouxer snapshot + journal, reavaliar um arquivo por Agent ou SQLite atrás das mesmas portas (`ProjectRepository`/`AgentRepository`).

### 3. Event Bus síncrono em memória, com entrega na ordem do commit

- `EventBusPort` (`publish`/`subscribe`) no Domain; `InMemoryEventBus` na Infrastructure. Entrega **síncrona**, na ordem de subscrição, fora de qualquer lock. Um subscriber que devolve `Err` ou entra em pânico (`catch_unwind`) é isolado e registrado (`event_bus.subscriber_failed`, sem o payload); a entrega continua. **Isso exige `panic = "unwind"`: não configurar `panic = "abort"` nos perfis.** `Subscription` cancela a inscrição no `Drop` e é `Send + Sync`.
- **Ordem por stream (§18.5):** o `AgentManager` enfileira os eventos de cada mutação numa caixa de saída enquanto ainda segura o lock de mutação e os entrega depois de soltá-lo, um único "drenador" por vez. A ordem de entrega é a do commit e um subscriber que reentra na API não causa deadlock (a mutação reentrante só enfileira).
- Por transição válida saem dois eventos com `{agent_id, from, to, reason}` e o `correlation_id` do comando: `agent.state_changed` e o específico (`agent.ready`…). Também `agent.created` e `agent.removed`. As constantes de tipo vivem em um só lugar (`event::event_types`); a S5 (5.7) as estende com `session.*`/`process.*`/`core.*`.
- **Limitações (V1.0/V1.5, Plan §18.6):** um subscriber lento ou travado bloqueia o publisher e os demais subscribers (backpressure e coalescência são V2); uma publicação reentrante feita diretamente no bus por um subscriber é entregue antes dos subscribers restantes do evento externo (os eventos do `AgentManager` não sofrem isso por causa da caixa de saída). Sem journal nem replay.

### 4. `RuntimeRegistryPort` mínimo

- O TODO 3.5 exige validar "runtime registrado", mas o registry de runtimes é a tarefa 7.6. A S3 cria só a porta de **uma** pergunta (`is_registered(&RuntimeId)`), com um consumidor real (`create_agent`); a S7 a evolui para o `RuntimeRegistry` completo, sem criar um segundo mecanismo.
- A produção da S3 registra **nada** (`StaticRuntimeRegistry` vazio): até a S4 registrar o primeiro adapter, `create_agent` no app real responde `agent.runtime_not_registered`. O ponto de injeção é `cortex_bootstrap::start_with(options, runtimes)`; `start(options)` chama `start_with` com o registry de produção. Os testes e a S4 reutilizam esse ponto.

### 5. Casos de uso da Cortex API

- `create_project`, `list_projects`, `create_agent`, `get_agent`, `list_agents`, `update_agent_config` (nome e/ou `config`; recusado com `agent.state_conflict` enquanto o Agent pode ter Session; `runtime_id` é imutável), `remove_agent`, `subscribe_events` (delegação fina: a Presentation não importa o Domain). Os tipos que aparecem na API são reexportados pela Application.
- Cada comando gera o seu `correlation_id` (§18.8); uma falha é registrada **uma vez**, na fronteira (`api.command_failed`, `Warn` para erros de usuário, `Error` nos demais).
- Comandos que escrevem só são aceitos com o Core em `READY` (`core.not_ready`); leituras são aceitas em `STARTING`, `READY` e `DRAINING`. Em `STOPPED` tudo é recusado (§7).
- `create_agent` valida nome → `runtime_id` → `config` → projeto existente → runtime registrado, e nada é persistido se um passo falha. Criar não inicia nada (criado ≠ iniciado).

### 6. Dublês de teste compartilhados

`cortex-domain` expõe `testing` (`cfg(test)` ou feature `testing`) com relógio, IDs, repositórios, bus gravador, filesystem e registry falsos. Application e Infrastructure o usam como `dev-dependency`; não entra em builds de produção.

### 7. Revisão de endurecimento (auditoria pós-S3)

Auditoria do Core antes da S4; nenhuma funcionalidade nova, só correções de contrato.

- **Admissão e shutdown (I-L3):** o `CortexApi` conta os casos de uso admitidos (`Mutex<{phase, in_flight}>` + `Condvar`). A admissão e a leitura da fase acontecem na mesma seção crítica, então não há janela entre "passou no check" e "executa". `DRAINING` recusa escritas novas; `DRAINING → STOPPED` espera os admitidos terminarem (inclusive o log da falha deles), e só então o composition root libera o lock da instância. Em `STOPPED` toda chamada, inclusive leitura, é recusada com `core.not_ready` **sem log**: o diretório de dados e o `cortex.log` podem já pertencer a outra instância. A S5 (5.3) evolui este mesmo mecanismo (parar Agents/Sessions/Processes, timeout global); não cria outro.
- **Restrição:** `shutdown`/`advance_lifecycle(STOPPED)` nunca podem ser chamados de dentro de um caso de uso ou de um subscriber (esperariam por si mesmos). Leituras contínuas e sobrepostas em `DRAINING` adiariam o `STOPPED`; não existe polling (TODO, "sem polling").
- **Erros:** a falha registrada na fronteira (`api.command_failed`) leva também `message` e, quando existe, `cause` (a cadeia `source()`), porque o log é o único lugar onde o operador vê uma falha de integração. `ErrorCategory` é reexportada pela Application: a Presentation não importa o Domain e precisa distinguir as categorias. O Domain não cita nenhum runtime (a remediação de `validation.invalid_runtime_id` era `claude-code`).
- **Persistência:** uma coleção que repete um ID (edição manual) é `storage.corrupt_record` e nunca é regravada; antes, `remove_agent` apagava uma cópia e respondia sucesso com o Agent ainda listado. O `storage.corrupt_record` de JSON inválido ganhou a mesma remediação do registro inválido.
- **Event Bus:** soltar a `Subscription` interrompe a entrega dos eventos publicados depois; um evento cuja entrega já começou em outra thread ainda pode chegar (documentado nas portas).

**Fronteira para a S4 (restrições verificadas, nada implementado):**

- `AgentManager` continua dono só do estado do Agent; spawn, I/O de processo, parsing de saída e Session não entram nele. O lock `mutation` nunca é segurado durante chamada a adapter ou processo: start é `transition(STARTING)` → I/O fora do lock → `transition(READY|FAILED)`.
- `transition()` trata transição inválida como defeito interno. Comandos do usuário (start/stop concorrentes) precisam de um check-and-transition sob o mesmo `mutation`, respondendo `agent.state_conflict` (categoria usuário), como `refuse_while_live`.
- A resolução `runtime_id → adapter` evolui a `RuntimeRegistryPort` (§4); não nasce um segundo registry.
- `agent.output` não passa pelo Event Bus síncrono (Plan §18.7): canal próprio com ring buffer; no bus, só marcos.
- Saída não solicitada do processo principal não é "Agent concluído" (não existe `COMPLETED`): vira `CRASHED` com causa. A causa de `FAILED`/`CRASHED` precisa ser persistida no Agent (campo opcional com `#[serde(default)]`, sem mudar `schema_version`); hoje ela só existe no evento.

## Catálogo de erros introduzido

Usuário: `validation.invalid_name`, `validation.invalid_runtime_id`, `validation.invalid_config`, `project.invalid_root`, `project.not_found`, `agent.not_found`, `agent.state_conflict`, `agent.runtime_not_registered`, `core.not_ready`. Internos: `project.duplicate_id`, `agent.duplicate_id`, `storage.serialize_failed` (defensivo), `state.invalid_transition`. Integração: `storage.corrupt_record`, `storage.unsupported_schema_version`, erros de filesystem.

## Limitações conhecidas e pontos em aberto

- `Project` guarda só `created_at` (não há operação de atualização); `root_path` é guardado como informado, sem normalização nem detecção de duplicidade.
- `update_agent_config` não publica evento: o catálogo do Plan §18.2 não tem `agent.updated`. Decidir junto com o catálogo da S5 (5.7).
- "Sem segredos em `config`" (§8.3.9) é regra documentada, não verificada: o Core não tem como reconhecer um segredo numa string. O tratamento de credenciais vem com Permissions (V2).
- `FAILED` é tratado como "sem Session viva" (removível/editável). A S4 (4.4) precisa garantir que a falha de start desfaz Session/Process antes de levar o Agent a `FAILED`.
- Sem cache de leitura: `get/list` leem o arquivo a cada chamada (consistente com a instância única, I-L3).
- O app real não cria Agents até a S4 registrar o primeiro runtime (decisão 4).
- `CortexError` não tem o campo `retryable` do Plan §45.3: entra com o primeiro consumidor (idempotência da S5 ou `retry_policy` da S8).
- Campos novos opcionais (`#[serde(default)]`) não mudam `schema_version`; mudança incompatível exige migração, que só existe a partir da S17. `projects` e `agents` compartilham a constante de versão até a primeira mudança incompatível de um deles.

## Como executar

```bash
cargo test -p cortex-domain -p cortex-application -p cortex-infrastructure -p cortex-bootstrap
```

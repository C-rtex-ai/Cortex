# ADR 0016 — Hooks e behaviors: políticas tipadas lidas no boot, execução isolada e liberação por ociosidade

- **Status:** aceito (Sessão 11)
- **Data:** 2026-10-17
- **Contexto:** a S11 (TODO 11.1–11.5; Plan §42–43) adiciona extensões determinísticas ao lifecycle (hooks) e políticas configuráveis (behaviors), sem lógica crítica em prompts. Ela se apoia no que já existe: o Event Bus síncrono com Outbox (S3/S5), o Agent Manager com `request_stop_if`, os slots de processo presos à Session (S5), a `retry_policy` e o dispatcher do Orchestrator (S8), e o `PermissionCheck` (S6). Ficam de fora: hooks que executam comandos, scripts, *blocking gates* (`on_error: block` do Plan §42.4), behaviors de isolamento, loop, comunicação e autonomia (S21–S23), o modo de roteamento `manual/policy/auto` (S12), o fluxo de review (S19) e qualquer UI de edição (as telas são somente leitura; ver "Telas").

## Decisões (confirmadas com o usuário)

1. **Onde ficam.** `hooks.json` e `behaviors.json` no data dir (`{"schema_version": 1, "hooks": [...]}` / `{"schema_version": 1, "behaviors": [...]}`), lidos uma vez no boot; uma mudança vale no restart, como o `config.json`. O escopo vem em cada entrada: `"global"`, `{"project": id}` ou `{"agent": id}`. Nada é lido da raiz do projeto: um Agent escreve no repositório e poderia criar hooks para si.
2. **Validação por entrada.** Cada entrada é validada sozinha. Uma entrada inválida é registrada (`hook.invalid`/`behavior.invalid`, com índice, nome e motivo) e nunca roda; as outras continuam valendo. Um arquivo ilegível, que não é JSON ou com outro `schema_version` não aplica nada e também é registrado. Nada disso impede o boot (I-L5).
3. **Review.** O behavior de review é tipado, validado e resolvido pela precedência, mas **não é aplicado** até a Task ter `REVIEWING` (S19): `EffectiveBehaviors::REVIEW_ENFORCED` é `false`, e o boot registra `behavior.review_not_enforced` para cada behavior que o exige. Nenhum fluxo de revisão foi inventado.
4. **Origem e recursão.** A cadeia de hooks por trás de uma Task criada por hook é persistida nela (`Task.origin`, campo opcional e aditivo em `objectives.json`) e vai no payload de todo evento `task.*` como `hook_origin: {"hooks": [...], "depth": n}`. Um hook nunca roda para um evento causado pela própria cadeia, e nenhuma cadeia passa de `MAX_HOOK_DEPTH = 3`.
5. **Permissões.** As ações rodam pelos use cases do Core como um chamador novo, `hook` (`CallerKind::Hook`, `Origin::Hook`), no `PermissionCheck` existente: lê, envia mensagem (`send_to_agent`) e cria objetivo (`create_objective`); nunca uma ação de controle (start/stop/interrupt/cancel) nem `create_agent`. O texto da mensagem e da Task é estático: nenhum template copia o payload, então a saída de um Agent nunca chega a outro por um hook.

## Hooks

- **Definição** (`cortex_domain::hook`). `name` (slug único no arquivo), `scope`, `enabled` (padrão `true`), `trigger`, `filter`, `order` (inteiro, padrão 0), `action` e `timeout_ms` (padrão 10 000, de 100 a 60 000). Campos desconhecidos tornam a entrada inválida, inclusive na ação.
- **Gatilhos.** Só os do TODO, todos do catálogo: `agent.created`, `agent.ready`, `agent.failed`, `agent.crashed`, `task.started`, `task.completed`, `task.failed`. Nenhum `hook.*` pode ser gatilho, então os eventos de auditoria nunca disparam outro hook.
- **Filtro tipado.** `agent_id`, `runtime_id`, `task_type` (só gatilhos `task.*`) e `failure_code` (só `agent.failed`, `agent.crashed` e `task.failed`), comparados por igualdade com os `TriggerFacts`. Os fatos vêm do payload do evento e, quando falta algo, do Agent ou da Task que ele nomeia (projeto, runtime, tipo e o Agent da tentativa que o evento nomeia por `execution_id`, não da última: o worker pode ler a Task depois que um retry já começou em outro Agent). Um fato que não pôde ser lido nunca casa (fail closed).
- **Ações** (fechadas): `notify {message}` (executada no próprio worker: vai no `hook.executed` e no log `hook.notification`), `send_message {agent_id, text}` (`send_to_agent`) e `create_task {title, description, task_type, priority, agent_id?}` (`create_objective` com uma Task no projeto do evento, que herda a origem). `run_command`, scripts e qualquer outro tipo são recusados na leitura.
- **Ordem.** O catálogo guarda os hooks válidos ordenados por `(order, name)`. Como `name` é único, a ordem nunca depende do arquivo. Nomes repetidos invalidam todas as entradas com aquele nome. Cada arquivo aceita até 64 entradas; as que passam do limite são inválidas uma a uma, e as anteriores continuam valendo.
- **Execução** (`cortex_application::hooks`):
  1. O assinante do Event Bus só copia o evento para uma fila limitada (64), e só enquanto o Core está `READY`: eventos de antes do `READY` (a recuperação do boot) e do `DRAINING` em diante não disparam hooks. Com a fila cheia, o evento é descartado e registrado (`hook.failed`, `hook.queue_full`). O publisher nunca espera.
  2. Um worker por Core pega os eventos em ordem de publicação. Para cada um, lê os fatos, escolhe os hooks em ordem e os roda um depois do outro.
  3. Antes de rodar, a guarda de recursão: hook na cadeia → `hook.recursion_blocked`; cadeia com 3 → `hook.depth_exceeded`.
  4. `send_message` e `create_task` rodam numa thread própria. O worker espera no máximo o `timeout_ms`. Uma ação que passa do timeout não pode ser cancelada com segurança (é um use case em andamento): fica registrada como `hook.timeout` com `outcome_unknown: true`, termina sozinha, e o resultado tardio vai para o log (`hook.late_outcome`). Com 4 ações abandonadas ainda rodando, uma ação nova é recusada (`hook.saturated`), o que limita as threads.
  5. Erro da ação (`hook.action_failed`, com o código do use case), pânico (`hook.panicked`) e falha ao criar a thread são isolados: o próximo hook roda e o publisher não é afetado.
  6. Todo hook que dispara termina em `hook.executed` ou `hook.failed`, sob o `correlation_id` do evento gatilho, com `hook`, `action`, `scope`, `trigger`, `trigger_event_id`, `origin`, `duration_ms` e o resultado (`message`, `agent_id` ou `objective_id`/`task_id`) ou o `code`/`message` da falha. Filtro que não casa e hook desabilitado não geram evento.
  7. Nenhum lock é mantido durante uma ação. O worker segue as fases do Core como o dispatcher: começa no `READY`, para no `DRAINING` (descarta a fila, registrando quantos eventos, e espera o hook em andamento, no máximo 60 s) e a thread termina antes do `STOPPED`.
- **Linhagem.** Uma Task criada por hook guarda a cadeia. Os eventos `task.*` dela a carregam no payload; um `agent.*` com `execution_id` (o Agent saindo de `BUSY`) herda a cadeia da Task daquela tentativa. Assim, "hook em `agent.ready` que cria Task" para no segundo `agent.ready`, e não vira laço. `notify` e `send_message` não criam nada que leve a cadeia; um crash assíncrono depois de uma mensagem não é atribuído a ela (limitação conhecida, sem laço possível: o hook mandaria mensagem a um Agent parado, o que falha).

## Behaviors

- **Definição** (`cortex_domain::behavior`). `name`, `scope`, `enabled` e as políticas, todas com campos opcionais:
  - `retry`: `max_retries` (0 a 5), `backoff_ms` e `max_backoff_ms` (100 ms a 1 h; na mesma entrada, máximo ≥ base), `retry_on` (`"failed"` e/ou `"crashed"`; `"fatal"` e `"user_action_required"` são recusados: uma falha dessas nunca é repetida);
  - `review`: `required`, `task_types`, `reviewers` (1 a 3), declarado e não aplicado (decisão 3);
  - `idle`: `release_after_secs`, 0 (nunca) ou 60 s a 7 dias;
  - `routing`: `prefer_runtime {tipo de Task: runtime}`; não vale no escopo de Agent, porque escolhe um Agent.
- **Precedência.** Campo a campo, o nível mais específico que define o campo vence: padrão do Cortex < global < projeto < agent. Dois behaviors habilitados do mesmo nível com valores diferentes para o mesmo campo são um conflito: nenhum dos dois vale, o conflito aparece em `EffectiveBehaviors::conflicts`, e o nível abaixo decide (como as skills `ambiguous` do ADR 0014). Valores iguais concordam. Só behaviors do mesmo escopo competem num nível, então o boot encontra todos os conflitos sem conhecer os Agents (`BehaviorCatalog::conflicts`) e registra cada um (`behavior.conflict`). `resolve` é puro e não depende da ordem do arquivo nem de iteração de `HashMap`. Cada valor efetivo informa o nível e o behavior que o definiu.
- **Retry (S8).** `create_objective` resolve os behaviors do projeto e do Agent atribuído e grava a `RetryPolicy` resultante na Task; o `max_retries` da própria Task, quando informado, é mais específico. O Orchestrator aplica a política como antes, agora também com `retry_on`. Um `max_backoff_ms` menor que o `backoff_ms` vindo de outro nível sobe até ele. `RetryPolicy.retry_on` é aditivo: o que a S8 gravou carrega com as duas classes, como a S8 já repetia.
- **Roteamento padrão.** O dispatcher (regra trivial da S8) prefere, para uma Task sem Agent atribuído, um candidato no runtime preferido para o tipo dela; a preferência nunca exclui ninguém. O modo `manual/policy/auto` e o Router ficam para a S12.
- **Permissões.** Um behavior não tem caminho até o `PermissionCheck`. Um campo `permissions` é reconhecido só para ser registrado: o boot grava `behavior.permission_ignored` com todo nome que ele cita, em qualquer profundidade e forma (chaves e textos), e com o que é crítico (`git.force_push`, `deploy`, `filesystem.delete`, I-S3, sem diferenciar maiúsculas); o resto do behavior continua valendo. Qualquer outro campo desconhecido invalida a entrada.

## Liberação por ociosidade (TODO 11.5)

- **Atividade real.** A Session guarda `last_activity` no relógio do Core: abertura e ativação, início e fim de turno, saída do processo, bytes do terminal e digitação no terminal. A digitação é contada antes de chegar ao processo e recusada se a liberação já foi reivindicada, então uma liberação nunca corta o que acabou de ser digitado. Ociosa = `ACTIVE`, sem tentativa vinculada, sem turno em andamento e sem liberação reivindicada. A ausência de eventos não conta como ociosidade.
- **Monitor.** Uma thread por Core, ativa só se algum behavior define `idle`. Ela dorme até o prazo mais cedo e é acordada quando um Agent fica `READY`. Um Agent em uso é olhado de novo um período depois, o mais cedo em que poderia vencer. Não há timer por Agent nem polling.
- **Decisão atômica e cercada.** A liberação é um use case (`release_idle_agent`, recusado com o Core drenando): `request_stop_if` do Agent Manager confere, sob o lock dele, `READY` e a reivindicação na Session (`claim_idle_release`). Por isso ela é atômica com o claim de uma Task (`request_busy`). A reivindicação faz a Session recusar input, turno, tentativa e terminal a partir dali (`agent.state_conflict`), então nada que chegue depois da decisão se perde. Se o stop não puder ser gravado, a reivindicação é desfeita. Depois, `close_session` encerra Session e Process pelo caminho normal: `STOPPING → STOPPED`, slot devolvido, identidade e configuração mantidas, motivo `idle release` no evento e `agent.idle_released` no log. É uma parada, nunca crash nem remoção.
- **Corridas.** Só um Agent `READY` é liberado: start, stop e shutdown em andamento vencem. Um Agent removido não é erro. O monitor segue as fases do Core como o dispatcher.

## Telas (somente leitura)

Pedidas pelo usuário depois do fechamento da sessão, no padrão da tela Skills. A edição continua pelos arquivos e vale no restart.

- **Core.** `list_hooks()` devolve os hooks válidos na ordem de execução, as entradas inválidas e as últimas 50 execuções, da mais nova para a mais antiga. O engine as guarda em memória: hook, gatilho, resultado, código e mensagem, duração, cadeia e efeito. `list_behaviors(agent_id?)` devolve os behaviors válidos, as entradas inválidas, as permissões ignoradas, os conflitos e, para um Agent, os valores efetivos com a origem de cada um (`agent.not_found` se ele não existe). As duas são leituras do desktop (`run_use_case`, `Read`), sem tool MCP.
- **Host.** Comandos `list_hooks` e `list_behaviors`. Os DTOs mostram cada campo com o caminho do arquivo (`retry.max_retries`) e um valor legível (`1000 ms`, `failed, crashed`). O host passa a encaminhar `hook.executed` e `hook.failed` à janela.
- **UI.** Os itens Hooks e Behaviours da barra lateral deixam de ser placeholders.
  - Hooks: tabela das definições (ação, gatilho, escopo, ordem, filtro, timeout, estado), entradas inválidas e execuções recentes. A tela se atualiza sozinha a cada execução anunciada.
  - Behaviours: tabela das definições com os campos que cada uma define, entradas inválidas, permissões ignoradas, conflitos e os valores efetivos do Agent escolhido, com o aviso de review declarado e não aplicado.

## Contratos alterados

- `CortexApi::new` devolve `Arc<CortexApi>` (`Arc::new_cyclic`): os hooks e o monitor rodam use cases no próprio Core a partir das suas threads, com `Weak`, sem ciclo. O composition root e o fixture deixam de embrulhar em `Arc`.
- `ApiDependencies` ganha `hooks: HookCatalog` e `behaviors: BehaviorCatalog`.
- `CallerKind::Hook`, `Caller::Hook { origin }`, `Origin::Hook`.
- `RetryPolicy.retry_on`, `Task.origin`, `ObjectiveDraft.origin`, `Candidate.runtime_id`, e `plan_dispatch` recebe a preferência de runtime.
- Catálogo de eventos: `hook.executed` e `hook.failed`; `hook_origin` no payload de `task.*` de Tasks criadas por hook.

## Validação

- `cargo clippy --workspace --all-targets -- -D warnings` limpo. Os arquivos da sessão estão formatados; o `cargo fmt --all --check` acusa só arquivos de outras sessões já no HEAD (`cortex-application/src/runtimes.rs`, `setup.rs` e os três adapters).
- `cargo test --workspace --exclude cortex-desktop` verde: domínio 191, aplicação 212 (estável em 3 repetições), infraestrutura 109 + 32, MCP 68, adapters 41/40/48, composition root com a nova suíte `hooks` (2 testes; o real fica `#[ignore]`). `cargo check -p cortex-desktop` OK.
- Real, pelo composition root com Claude Code (haiku), `cargo test -p cortex-bootstrap --test hooks -- --ignored`: uma Task concluída disparou o hook de notificação em `task.completed` (duração registrada); depois de 60 s ocioso o Agent foi liberado (`agent.idle_released`, `claude.exe` encerrado); com `resources.max_active_processes: 1`, o slot voltou e outro Agent iniciou. Regressão da V1.0 com o runtime real (`--test runtime -- --ignored`) 4/4, sem processo órfão.
- Revisão independente com dois revisores (concorrência/ciclo de vida e segurança/contratos): nenhum achado alto; 2 médios e 6 baixos corrigidos e cobertos por teste.

## Divergências registradas

- O Plan §42.3 lista `agent.started`, `worktree.created` e `permission.requested` como gatilhos. Os dois últimos ainda não existem, e `agent.started` não está no catálogo (há `agent.starting`/`agent.ready`). Vale a lista do TODO.
- O Plan §42.4 prevê `on_error: ignore | warn | block?` e ação "executar comando permitido". Na V1.5 todo hook é não bloqueante (falha = `hook.failed`), e comandos estão fora do escopo do TODO.
- O Plan §18 prevê `causation_id` só na V2. A marca de origem vai no payload (`hook_origin`) e na Task, não no envelope.
- O Plan §43.3.4 pede que mudanças de behavior gerem evento. Como os arquivos são lidos só no boot, a auditoria é o registro do boot (`policies.loaded` e os registros por entrada); não há `behavior.changed` em tempo de execução.

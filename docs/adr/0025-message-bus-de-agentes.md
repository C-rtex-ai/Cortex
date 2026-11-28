# ADR 0025 — Message Bus de agentes

- **Status:** aceito e implementado (sessão 09 da sprint `Planning/sprint-orquestracao/`, decisões do usuário de 2026-10-23); revisado em 2026-11-28 (WIT-55: tópico, Task e coordenador).
- **Data:** 2026-10-23
- **Contexto:** agentes não tinham como falar entre si. O que existia (passo 1 do prompt):
  - **Event Bus** (`EventBusPort`, `InMemoryEventBus`): fatos síncronos para qualquer interessado, sem destinatário, sem estado, sem resposta. Um subscriber que falha ou entra em pânico é registrado e não atinge os outros nem o publicador. Continua assim: eventos são fatos, não RPC (I22).
  - **`send_message`** (MCP) / `send_to_agent`: texto do usuário para a sessão de um Agent, que inicia um turno. `BasicPermissions` nega essa ação a Agents justamente porque uma mensagem de Agent para Agent por ali passaria por fora do Message Bus (ADR 0008, I24).
  - **Credencial por Session**: o MCP resolve o token da Session em `Caller::Agent { agent_id, session_id }`. É daí que vem o remetente, nunca do conteúdo.
  - **Divergências do prompt:**
    - "Entrega": é por consulta. A mensagem fica na caixa do leitor até ele ler (`read_messages`) e confirmar (`ack_message`). O fato `message.sent` avisa quem assina o Event Bus. O bus não injeta mensagens no turno do agente: isso contornaria o Orchestrator e o controle de turno. O turno só recebe a contagem (decisão 9).
    - "Uma falha de subscriber não impede outros": os subscribers são os do Event Bus para os fatos `message.*`. O isolamento é o do `InMemoryEventBus`, verificado de ponta a ponta com o bus real.
    - Recusas não são gravadas no `messages.json`: viram o fato `message.rejected` com o motivo, mais o registro de falha do caso de uso. Assim um agente não enche o disco com recusas.
  - **Fora deste ADR:** encaminhar saídas e artefatos pelas dependências do DAG (sessão 10), UI das mensagens (sessão 16).

## Decisões

### 1. Mensagem é um objeto próprio, distinto de evento

- **Domínio** (`cortex-domain/src/message.rs`): `Message`, `Channel`, `Recipient`, `Sender`, `MessageKind`, `MessageState` e `MessageLog`, o único dono das transições. A Application resolve quem pertence ao canal, checa permissões e persiste.
- **Campos:** `message_id`, `sequence`, `channel`, `sender`, `recipient`, `reader` (o Agent que lê), `kind`, `action` (opcional), `body`, `correlation_id`, `reply_to`, `dedupe_key`, `sent_at`, `expires_at`, `state`, `finished_at`.
- **Tipos:** `status` (informação), `request` (pede algo, talvez uma ação do Core), `response` (responde a `reply_to`, que passa a ser obrigatório). A resposta herda o `correlation_id` da mensagem respondida; as demais, o da chamada que as postou.
- **Estados:** `PENDING → ACKED`, ou `PENDING → EXPIRED` quando o TTL passa antes.
- **Fatos** (`event_types`): `message.sent`, `message.rejected`, `message.acked`, `message.expired`. Nenhum leva o corpo: só ids, canal, remetente, leitor, tipo, ação e motivo.

### 2. Canal e pertença (decisão do usuário)

- **Canal** = projeto, ou um Objective do projeto. **Destinatário** = um Agent, ou uma Execution `RUNNING` (quem lê é o Agent dela).
- **Projeto:** pertencem os Agents do projeto.
- **Objective:** pertencem os Agents que rodam ou rodaram uma Execution dele ("participante"). Agents do mesmo projeto que nunca trabalharam no Objective ficam de fora.
- **Regras:**
  - Um Agent só posta num canal ao qual pertence, e só para um leitor desse canal (`message.out_of_scope`, kind `authorization_error`).
  - O usuário posta em qualquer canal, ainda só para um leitor do canal.
  - Uma Execution que terminou não recebe mais (`message.recipient_unavailable`). O Agent dela continua participante.
- **Leitura:** um Agent lê só a própria caixa, e só pode filtrar por um canal ao qual pertence. Como a pertença nunca encolhe (o projeto de um Agent é fixo; participante continua participante), isso basta para que um Agent só leia mensagens de escopos a que pertence. O usuário lê todas as caixas.
- O filtro de canal é exato: o canal do projeto não inclui os canais dos Objectives dele.

### 3. Limites (decisão do usuário: constantes no domínio)

| Limite | Valor | Ao passar |
| --- | --- | --- |
| Corpo | 8 KiB em UTF-8, medido antes da redaction; não vazio | `message.payload_too_large`, `message.empty` |
| TTL | 1 s a 24 h; padrão 1 h | `message.invalid_ttl` |
| Pendentes por leitor | 32 (contrapressão para quem envia) | `message.inbox_full` |
| Pendentes por Agent remetente | 32 (o usuário não tem esse teto) | `message.sender_limit` |
| Encerradas retidas | 512, as mais novas; as mais velhas saem na próxima escrita | — |
| Chave de dedupe | 1 a 128 caracteres | `message.invalid_dedupe_key` |
| Leitura | 32 por chamada, com `more` e cursor `after` | — |

Uma mensagem vencida deixa de contar nos tetos no mesmo instante, mesmo antes de a expiração ser gravada. O armazenamento fica limitado a 32 pendentes por Agent mais 512 encerradas.

### 4. Permissões: o canal não autoriza nada

- **Ações novas** (`Action`): `post_message` (write), `read_messages` (read) e `ack_message` (write). `BasicPermissions` dá a Agents `post_message` e `ack_message`, e nenhuma outra escrita. Hooks não postam e não têm caixa.
- **Pedido de ação:** um `request` pode nomear uma ação do Core (`Action::as_str`: `list_tasks`, `get_task`...).
  - O bus recusa com `permission.denied` se o `PermissionCheck` negar a ação ao remetente **ou** ao leitor (um Agent). Assim um Agent não pede a outro o que ele mesmo não pode fazer, e nem o usuário usa o canal para pedir a um Agent o que o Agent não pode.
  - Nomear a ação não concede nada. O leitor só age pelas próprias tools, sob as próprias permissões.
- **Corpo:** é conteúdo não confiável. O Core nunca o lê como comando, ação ou permissão: a ação é um campo tipado e validado, nunca extraído do texto.
  - O corpo é redigido antes de ser gravado: os segredos que o Cortex conhece (os da verificação, as credenciais das Sessions, o token MCP do usuário) e os formatos de token.
  - O `Redactor` desses valores foi extraído para `CortexApi::redactor`, que a verificação também usa.
- **Remetente:** vem da credencial (`CallContext`), nunca da mensagem.

### 5. Entrega, ordem, ack e duplicação

- **Ordem:** cada mensagem recebe um `sequence` crescente, gravado com o próximo valor (`next_sequence`). A ordem de toda leitura é a do `sequence` e sobrevive a reinício e a poda.
- **Ack idempotente:** só o leitor (ou o usuário) confirma. Confirmar de novo devolve a mensagem sem mudança e sem segundo `message.acked`. A mensagem de outro Agent é `message.not_found`, indistinguível de uma que não existe. Uma vencida é `message.expired`.
- **Duplicação:** uma `dedupe_key` repetida pelo mesmo remetente devolve a primeira mensagem (`duplicate: true`). Não grava nada e não publica nada. A chave vale enquanto a mensagem estiver guardada.
- **Expiração:** `MessageLog::expire` roda dentro de cada escrita (post e ack). A leitura já esconde a mensagem vencida sem gravar nada. O fato `message.expired` sai na escrita seguinte do bus.

### 6. Persistência

- `messages.json`, `schema_version` 1, `{"next_sequence": n, "messages": [...]}`, gravado de forma atômica pelo `StoragePort` (`FileMessageRepository`).
- A leitura valida o registro: ids únicos e `sequence` crescente abaixo de `next_sequence`. Um registro quebrado é `storage.corrupt_record`; uma versão mais nova é `storage.unsupported_schema_version`.
- Mensagens pendentes sobrevivem ao reinício; o TTL conta pelo relógio de parede.

### 7. Concorrência e falha

- O bus tem um lock próprio (`message_writer`) que serializa as escritas: lê o log, aplica a mudança, poda e grava.
- A pertença é resolvida antes, sem o lock do bus, lendo Agents e Objectives. O lock do Orchestrator nunca é tomado com o do bus. Nenhum runtime é chamado.
- Os fatos são publicados depois de soltar o lock.
- Uma falha de gravação devolve o erro (`Integration`), publica `message.rejected` e não muda nada. Caixa cheia e loja quebrada não seguram o despacho: o teste roda um Objective até `COMPLETED` no Agent cuja caixa está cheia, com o armazenamento falhando.

### 8. Superfícies (decisão do usuário)

- Três tools MCP finas: `post_message`, `read_messages` e `ack_message`.
  - Endereço: `to_agent_id` ou `to_execution_id`, exatamente um.
  - O objeto `Message` está documentado em `docs/reference.md`.
  - O mapa de `kind` trata os códigos novos: `message.not_found` e `execution.not_found` são `not_found`; `message.inbox_full`, `message.sender_limit`, `message.expired` e `message.recipient_unavailable` são `state_conflict`; `message.out_of_scope` é `authorization_error`.
- UI: sessão 16.

### 9. Aviso de caixa no turno (pedido do usuário, mesmo dia)

- Quando o Cortex inicia um turno para um Agent (a instrução de uma Task ou o input do usuário), `InboxNotifier` acrescenta uma linha se há mensagens esperando por ele: `[Cortex] N messages from other agents wait in your inbox...`, com as tools `read_messages` e `ack_message`.
- **Só a contagem.** Nenhum corpo, remetente ou ação entra no turno; o texto de outro agente continua chegando só pela tool, marcado como dado.
- **Sem turno extra.** Um Agent ocioso não é acordado: ele vê o aviso no próximo turno que receber. Acordar Agents gastaria turnos de modelo e disputaria o Agent com o despacho.
- **Desligado sem MCP**, porque aí o Agent não tem como ler.
- **Nunca segura o turno.** Se o log não puder ser lido, o turno segue sem aviso e fica o registro `messages.notice_skipped`.

## Alternativas descartadas

- **Injetar a mensagem no turno do leitor.** Mudaria o turno fora do Orchestrator e misturaria texto de outro agente com instrução de tarefa.
- **Usar o Event Bus como transporte.** Evento é fato sem destinatário, sem estado e sem ack. O plano (§19.1) separa os dois.
- **Gravar as recusas.** Daria a um agente uma forma de crescer o arquivo sem teto. O fato e o log bastam para ver a recusa.
- **Pertença por projeto no Objective, ou limites no `config.json`.** Recusadas pelo usuário em favor das opções recomendadas.

## Limites e riscos

- **Pertença verificada no envio.** Uma Execution que termina entre a checagem e a gravação ainda recebe a mensagem. O leitor é o mesmo Agent, participante do Objective.
- **Sem teto por tempo.** Não há limite de envios por minuto, só de pendentes. Um agente pode gerar muitos fatos `message.rejected`; cada um custa um evento e uma linha de log.
- **Aviso só no próximo turno.** Um Agent ocioso, sem Task nem input, não fica sabendo de mensagens novas até receber um turno (decisão 9).
- **Arquivo inteiro reescrito a cada escrita.** Com N Agents, até 32·N pendentes + 512 encerradas, de até 8 KiB cada. Com 10 Agents, o pior caso fica perto de 7 MB por escrita. Aceitável na escala atual; um log por anexação fica para quando medir.
- **Redaction é melhor esforço** (ADR 0020, decisão 4). O corpo continua não confiável depois dela.
- **Agent removido.** Suas mensagens pendentes ficam até o TTL.

## Evidência

- **Testes novos.**
  - Domínio (`message/tests.rs`, 15): ordem e cursor, isolamento por leitor e canal, leitura limitada, dedupe, corpo vazio/grande/no limite, TTL, redaction, ação só em request, resposta, caixa cheia, teto do remetente, ack repetido, expiração, poda, ida e volta do registro.
  - Repositório (1): ida e volta, registro corrompido, versão mais nova.
  - Application (`messages/tests.rs`, 8): isolamento entre projetos, escopo do Objective e Execution encerrada, ação pedida e corpo que "autoriza", caixa cheia e loja falhando com o despacho seguindo, TTL, duplicação, payload e redaction.
  - Bootstrap (`tests/messages.rs`, 3): tools MCP com as credenciais das Sessions, subscriber que falha e que entra em pânico no Event Bus real, ordem e ack depois de reiniciar.
- **Mutação.** Com a checagem de pertença desligada (`belongs` sempre verdadeiro), os 2 testes de isolamento da Application falham.
- **Resultados (2026-10-23).**
  - `cargo test --workspace --exclude cortex-bootstrap --no-fail-fast`: tudo passou. domain 314, application 262, infrastructure 148 + 2 + 32, mcp 69, desktop 51 + 1, adapters 48 / 55 / 73.
  - `cargo test -p cortex-bootstrap --no-fail-fast` com todos os binários menos `codex` (antivírus): tudo passou, exceto dois.
    - `mcp.rs` ainda esperava 18 tools. Corrigido e reexecutado: passou.
    - `agents.rs` `a_shut_down_core_refuses_commands_so_it_cannot_write_into_a_data_dir_it_released` falhou uma vez: uma linha `runtime.health_changed` gravada 1 ms depois de `core.stopped`. Rodado 12 vezes isolado: 0 falhas. É uma corrida da sonda de saúde do runtime com o desligamento, em código que esta sessão não tocou.
  - `cargo clippy --workspace --all-targets -- -D warnings`: limpo. `rustfmt --check` nos arquivos tocados: limpo. `git diff --check`: limpo.
  - `apps/docs`: `npm run build` e `npm run check` passaram (8 páginas, 423 referências).
- **Aviso no turno (decisão 9).** Domínio: contagem e texto do aviso (1 teste). Application (2 testes): aviso no input do usuário e na instrução da Task, sem corpo; input intacto sem mensagens, sem MCP e com o armazenamento ilegível.
- **Não feito.** Nenhuma execução com modelo real (D-09): o bus não depende de runtime.

## Handoff

Próxima sessão (10): encaminhar saídas e artefatos pelas dependências do DAG. O bus desta sessão serve para conversa entre agentes. O resultado de uma Task para as dependentes deve sair do resultado tipado da Execution, e não de mensagens.

## Revisão (2026-11-28): tópico, Task e coordenador (WIT-55)

Sessão 3 da sprint CORE EVOLUTION ("Colaboração: comunicação entre agentes"). A inspeção mostrou que quase tudo o que o prompt pedia já existia: este barramento (envio, ordem, TTL, ack, dedupe, recusas observáveis), a colaboração nativa do ADR 0037 (comando `cortex`, delegação rastreada com proteção contra laço, despertar com teto) e o grupo principal (WIT-47). Ficaram três lacunas, fechadas aqui com as opções recomendadas que o usuário aceitou.

### 1. `topic`: o que a mensagem traz

- Campo novo `topic`: `chat` (padrão), `finding`, `decision`, `blocker`, `help`, `clarification`, `result` (`Topic` em `cortex-domain/src/message.rs`).
- **Regra com `kind`** (no `MessageLog::post`): `help` e `clarification` são `request`; `result` nunca é `request`. Fora disso, `message.invalid_topic`.
- **Conversa, conteúdo, operação e estado ficam separados:** `chat` é conversa; `finding`, `decision`, `blocker`, `help`, `clarification` e `result` são o que um agente compartilha; os avisos do Cortex continuam `Sender::Core`; mudanças de estado continuam só nos eventos e nos registros do Core.
- **Um tópico não muda nada.** Decisão do usuário: um `blocker` só informa, nunca bloqueia a Task; um `result` não a completa. O coordenador ou a pessoa agem pelas ferramentas de sempre (I24).

### 2. `task_id`: a Task de que a mensagem trata

- Opcional. A Application confere (`check_task_in`) que a Task é do projeto do canal e, num canal de Objective, desse Objective.
- Uma Task de outro projeto é `task.not_found`, igual a uma que não existe: o canal não revela Tasks de fora.
- Nomear a Task não dá permissão nem muda a Task.

### 3. Destinatário `coordinator`

- `Recipient::Coordinator`: quem lê é o Agent com papel Orchestrator (ADR 0035) do projeto do canal, resolvido no envio (decisão do usuário).
- Vale nos dois canais do projeto: o coordenador pertence ao projeto, mesmo sem ter rodado uma Execution do Objective.
- **Recusas:** nenhum Orchestrator no projeto é `message.no_coordinator`, com a remediação de endereçar um Agent ou postar no grupo; mais de um é `message.coordinator_ambiguous`, e o remetente nomeia o que quer pelo id.

### Registro e compatibilidade

- `topic` (omitido quando `chat`) e `task_id` (omitido quando ausente) são opcionais no `messages.json`. Um registro antigo é lido como `chat` sem Task, e uma mensagem `chat` é gravada como antes. O `schema_version` continua 1.
- Um binário anterior não lê uma mensagem endereçada a `coordinator`.
- Os fatos `message.sent` e `message.rejected` passam a levar `topic` e `task_id`, nunca o corpo: é o que a UI da Sessão 4 usa para separar conversa, descobertas e bloqueios.

### Superfícies

- **MCP `post_message`:** `to_coordinator`, `topic` e `task_id`. O objeto `Message` ganhou `topic`, `task_id` e `to: { "coordinator": true }` (`docs/reference.md`).
- **Comando `cortex send`:** `--to coordinator`, `--topic`, `--task`; `cortex inbox` mostra o tópico e a Task no cabeçalho de cada mensagem.
- **Skill de colaboração:** ensina os tópicos e diz para compartilhar o fato, não o contexto inteiro, com `--dedupe` para não repetir.

### Evidência

- **Domínio** (2 testes): regra tópico × tipo e a Task levada junto; registro antigo lido como `chat`, forma antiga mantida, `Recipient::Coordinator` serializado.
- **Application** (3 testes):
  - Dois agentes trocam `finding`, `help` (com dedupe), `blocker` e `result` sobre uma Task em execução. A repetição não grava nem publica nada. A Task continua `RUNNING`. Os fatos levam `topic` e `task_id` e nenhum corpo.
  - Task de outro projeto, inexistente ou de outro Objective é recusada, e um `result` como `request` também. Cada recusa vira `message.rejected`.
  - Coordenador: nenhum, um (lê e é o leitor), dois (ambíguo).
- **Comando `cortex`** (2 testes novos, 2 estendidos): parse de `--topic`/`--task`/`coordinator`, tópico inválido, envio ao coordenador sem consulta de pares, cabeçalho do inbox.
- Resultados das suítes no relatório da sessão (WIT-55).

### Limites

- **Um coordenador por projeto.** Com dois, o remetente precisa do id.
- **O coordenador não lê pelo filtro do Objective.** Ele não pertence ao canal do Objective para leitura filtrada e lê sua caixa sem filtro.
- **Nenhuma UI nova** (Sessão 4).
- **Grupo principal sem tópico.** O grupo (WIT-47) não ganhou tópico nem Task.
- **Nenhuma execução com CLI real** nesta revisão.

# ADR 0036 — Cortex CLI: paridade com o MCP e comunicação entre agents pelo terminal

- **Status:** aceito e implementado (branch `claude/youthful-pasteur-3lbmuz`, 2026-11-01; estende WIT-22).
- **Data:** 2026-11-01
- **Contexto:** o pedido era uma CLI oficial `cortex` com tudo o que o MCP oferece, saída humana e JSON, e conversa entre agents pelo terminal. O diagnóstico achou:
  - **MCP** (`crates/cortex-mcp`): 34 tools sobre os casos de uso `*_as` da `CortexApi`, autenticação por credencial (sessão, token do usuário, OAuth). Nenhuma regra fica na camada.
  - **Identidade do agent**: cada sessão recebe `CORTEX_MCP_URL` e `CORTEX_MCP_TOKEN`. O Core resolve a credencial em `Caller::Agent`. Nenhum adapter registra o MCP na configuração do CLI do agent, então sem um comando o agent tem endereço e token e nada com que chamá-los.
  - **Já existia** (WIT-22, ADR 0035, branch não mergeada `claude/relaxed-davinci-8uidgr`): o crate `cortex-cli` com 8 comandos de colaboração, o `PATH` da sessão, a pré-aprovação `approval.cortex_cli`, o sidecar do instalador e o barramento de mensagens do ADR 0025 (dedupe, TTL, ack, ordem).
  - **Orchestrator**: é o agendador de Tasks do Core, não um agent. O papel de agent orquestrador só existe como especificação (WIT-26).
- **Decisões do usuário nesta sessão (AskUserQuestion):** estender o WIT-22 em vez de criar uma segunda CLI; adiar `cortex orchestrator message` para o WIT-26; adotar os nomes agrupados do pedido (`cortex agents …`) e manter os antigos como apelidos.

## Decisões

### 1. A CLI é um cliente do servidor MCP, não uma segunda API

Cada comando é **uma** chamada `tools/call` ao endpoint local com a credencial da sessão. Contrato, validação, permissão, auditoria e erro são os da tool, por construção. Não há segundo servidor, IPC novo, banco paralelo nem regra duplicada. O "Local IPC / API Layer" do pedido é o próprio endpoint MCP em loopback. Ele já existia, é autenticado e é testado.

O que a CLI acrescenta é só apresentação: achar um agent pelo nome exato (via `list_agents`), preencher o `project_id` de uma mensagem com o projeto do leitor, renderizar texto (com o texto de outro agent entre marcas de dado), ler `--file` dentro da pasta atual, `--json` e códigos de saída.

### 2. Uma tabela, paridade testada

`SPECS` (`crates/cortex-cli/src/commands.rs`) liga cada comando a uma tool. Cada uma das 34 tools tem exatamente um comando. `cortex tools list` mostra o catálogo vivo. `cortex tools call <tool>` chama qualquer tool pelo nome, inclusive uma tool futura. Dois testes travam a paridade: `every_mcp_tool_has_a_command` (unidade) e `every_tool_of_the_endpoint_has_a_command` (servidor real).

| Categoria do pedido | Tools MCP | Comandos |
| --- | --- | --- |
| Agents | `list_agents`, `get_agent_status`, `create_agent`, `start_agent`, `stop_agent`, `interrupt_agent`, `send_message` | `agents list/inspect/create/start/stop/interrupt/prompt` |
| Comunicação | `list_peers`, `post_message`, `read_messages`, `ack_message` | `status`, `agents peers/message/inbox/ack` |
| Eventos | `poll_agent_events` | `agents events` |
| Tasks e aprovações | `list_tasks`, `get_task_status`, `cancel_task`, `approve_task`, `retry_task`, `reassign_task`, `integrate_task`, `delegate_task`, `get_delegation` | `tasks list/inspect/cancel/approve/retry/reassign/integrate/delegate/delegations` |
| Objectives e propostas | `create_objective`, `plan_objective`, `propose_objective`, `cancel/pause/resume_objective`, `list/edit/approve/reject_proposal` | `objectives …`, `proposals …` |
| Runtimes, projetos, skills | `list_runtimes`, `list_projects`, `list_skills` | `runtimes list`, `projects list`, `skills list` |
| Tools | `tools/list` e qualquer `tools/call` | `tools list`, `tools call` |
| Processos, gestão do MCP, hooks, behaviors, contexto, aprovação de tool requests | **nenhuma tool** (só na janela) | nenhum. Não se inventa operação para preencher categoria |
| Pausar, reiniciar, remover agent; papel de Orchestrator | **não existem** (WIT-26) | nenhum |

### 3. Nomes, apelidos e a regra de aprovação

Os nomes são `cortex <grupo> <verbo>`, como no pedido. `peers`, `send --to`, `inbox`, `ack`, `delegate --to`, `delegations`, `delegation` e `whoami` continuam valendo. A skill entregue a sessões já em andamento e o aviso de caixa do Core (`cortex inbox`) não quebram.

A pré-aprovação do ADR 0035 §7 (`parse_cli_call`) é sintática e não muda: uma chamada simples de `cortex` de um agent que entrou roda sem clique. Isso continua seguro com mais comandos, porque a credencial é a do agent e o Core nega o que ele não pode (`permission.denied`). **Só `--file` lê arquivo**, e é a palavra que a regra confere. `tools call --args '<json>'` tem aspas duplas e por isso espera a pessoa.

### 4. Saída

Sem `--json`, a saída é texto. Com `--json`, o stdout recebe exatamente um documento JSON e o stderr fica vazio:
- o `structuredContent` da tool, sem envelope novo, como `docs/reference.md` documenta;
- ou `{"error": {...}}`, o objeto de erro do MCP.

Os erros da própria CLI usam `cli.usage` (`usage_error`) e `cli.unreachable` (`unavailable`). `status` tem forma própria e documentada (`caller`, `me`, `project_id`, `collaboration`, `peers`). Códigos de saída: 0 feito, 1 recusado pelo Core, 2 argumentos, 3 inalcançável ou sessão encerrada.

### 5. Comunicação entre agents: o que vem de onde

| Requisito | Onde está |
| --- | --- |
| Remetente confiável | credencial da sessão. Não há flag de remetente, e `post_message` recusa campo desconhecido (`from`), como mostra o teste |
| Destinatário, entrega entre sessões, persistência | barramento do ADR 0025, `messages.json` |
| Duplicadas | `--dedupe`: seis envios concorrentes com a mesma chave viram uma mensagem |
| Agent offline | a mensagem espera na caixa até o TTL. A CLI diz isso, e a próxima sessão do agent a lê |
| Falha de entrega | recusa do Core com código (`message.inbox_full`, `message.out_of_scope`…) e saída 1 |
| Registro | fatos `message.*` no Event Bus e o log de casos de uso, como antes |
| Prioridade | **não existe** no barramento. `--priority` é recusado com o motivo, e `--kind request` é o caminho |

### 6. Orchestrator

`cortex orchestrator message` **não foi criado**. Nenhum agent tem o papel, e inventá-lo aqui duplicaria o WIT-26 e mudaria a definição existente. A skill diz ao agent que peça à pessoa, ou a um par com `--kind request`. Quando o WIT-26 criar `AgentRole::Orchestrator`, o comando passa a ser uma linha de `SPECS` que resolve o orquestrador do projeto e chama `post_message`, sem regra nova na CLI.

### 7. Agents de terminal entram na colaboração (substitui o ADR 0035, "Agents em modo terminal ficam fora")

Pedido do usuário na mesma sessão. Nada técnico impedia: a sessão de terminal já recebia `CORTEX_MCP_URL` e `CORTEX_MCP_TOKEN`, e o adapter do Claude Code já entregava skills nos dois modos. Bastou tirar o modo da condição de `joining`, e o mesmo caminho de início de sessão dá a skill e o `PATH`. `Standing::Terminal` deixou de existir.

Duas diferenças ficam explícitas:
- **Aprovação.** Quem pergunta é o próprio CLI, no console, como para qualquer comando nesse modo. O `approval.cortex_cli` do Cortex não participa, porque o Cortex não vê essas perguntas.
- **Sem despertar.** Acordar é entregar uma entrada, e no terminal a entrada é o console da pessoa: o texto se misturaria ao que ela digita, e o Core já recusa entrada para esse modo (`runtime.unsupported_in_terminal_mode`). `wake_idle_agents` pula esses agents antes de tentar, para não gerar `collaboration.wake_failed` a cada rodada. O participante leva `woken_when_idle: false`, que a janela mostra como "Terminal · not woken" e `cortex agents peers` como `not woken (terminal)`. A skill avisa os dois lados.

Só runtimes com `cortex_cli` entram (hoje, Claude Code). O OpenCode em terminal poderia rodar o comando, porque a pessoa aprova no console, mas a capacidade é por runtime e ficou como está.

## Alternativas descartadas

- **Segundo `cortex-cli` a partir do `main`.** Criaria dois desenhos concorrentes, que o WIT-22 já proibia.
- **IPC próprio (pipe nomeado, socket) entre a CLI e a Application.** Duplicaria transporte e autenticação, e a CLI deixaria de ter, por construção, as regras do MCP.
- **Uma tool `whoami` nova.** `list_peers` já devolve `me` e o projeto a partir da credencial.
- **Envelope JSON próprio (`{"ok":…,"result":…}`).** Um segundo contrato a manter. O resultado da tool já é estável e documentado.

## Limites

- **Só local.** A CLI recusa endpoint fora do loopback e não faz OAuth. Cliente remoto usa MCP.
- **Runtimes.** Só sessões Claude Code de projeto colaborativo recebem o comando no `PATH` (capacidade `cortex_cli`). A política do OpenCode nega shell. Codex não foi verificado (ADR 0035 §8). Para um runtime cujo sandbox bloqueie o comando, a evolução é registrar o MCP na configuração do runtime.
- **Agents de terminal** não são acordados e pedem aprovação no próprio console a cada `cortex`. Isso não foi exercitado com o CLI real (pseudoconsole só no Windows); a lógica está coberta por testes da Application.
- **Fora de projeto colaborativo**, o comando não está no `PATH`. Quem quiser usa o caminho do executável e as variáveis da sessão.
- **Windows.** O código usa só a biblioteca padrão e `cortex.exe` é um `.exe` real. Os testes desta sessão rodaram no Linux. Os testes que dependem de verificação por processo (Job Objects) continuam exigindo Windows.

## Evidência

- `cargo test -p cortex-cli`: 24 testes. Leitura de cada comando, apelidos, erros de uso, JSON, achar agent por nome, agent parado, recusa, inalcançável, `tools call`, marcas de dado, `--file`.
- `cargo test -p cortex-bootstrap --test cli`: 9 testes com Core, servidor MCP e binário reais. Conversa de duas sessões (descoberta → pedido → leitura → resposta → leitura), remetente não forjável, permissões negadas a agents, ciclo de vida pelo usuário, agent parado e credencial encerrada, concorrência e dedupe, paridade com `tools/list`, Core parado, `PATH`.
- `cortex-domain`: a regra de aprovação aceita os novos nomes e recusa `tools call --args '<json>'`.
- Agents de terminal (decisão 7): três testes da Application. Um agent de terminal entra com skill, `PATH` e credencial, e aparece como `joined` com `woken_when_idle: false`. Um agent estruturado aparece com `true`. Um agent de terminal com pedido esperando não é acordado: nada é digitado no console, não há evento de despertar nem `collaboration.wake_failed`, e a mensagem continua na caixa. Mutação: sem o pulo em `wake_idle_agents`, o último teste falha. Vitest: a janela mostra "Terminal · not woken".

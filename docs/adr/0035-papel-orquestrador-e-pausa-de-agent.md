# ADR 0035 — Papel de orquestrador e pausa de Agent

- **Status:** aceito e implementado (issue Linear WIT-26).
- **Data:** 2026-11-01
- **Contexto:** dois pedidos sobre o módulo de Agents.
  1. Um menu de contexto (clique direito) no card de um Agent com Pause, Stop, Start, Edit, Restart e Remove, todos operações reais do Core.
  2. Um papel "orquestrador": um Agent que só cria e configura outros Agents e troca mensagens, e que não escreve código nem executa trabalho, com a restrição aplicada no nível de runtime e de permissão, não só no prompt.
- **O que existia:**
  - Start, Stop, Restart, Edit e Remove já eram casos de uso com estados e regras próprias (ADR 0004, 0005). O botão Pause do card era um espaço reservado desabilitado, e `docs/user-guide.md` dizia que a pausa de Agent não existia. A pausa que existe (`pause_objective`, ADR 0033) é de Objective, não de Agent.
  - "Orchestrator" já nomeia o dono do ciclo de vida das Tasks (`cortex-domain/src/orchestrator.rs`, ADR 0011) e o painel da direita. O papel novo é de um Agent e não tem relação com ele; na UI e nos tipos ele se chama **papel** (`role`) e **Orchestrator** só no rótulo.
  - Um Agent com credencial de Session só lia e usava o Message Bus (`BasicPermissions`). `update_agent_config` era só do desktop, sem `Action`. O Claude Code roda com `--permission-prompts host --permission-prompt-tool stdio`, então **cada pedido de tool chega ao Core**, que responde (ADR 0030).
  - O usuário decidiu a semântica da pausa nesta sessão (AskUserQuestion): **reter um Agent ocioso**, a opção recomendada, e não "pausar depois do turno" nem congelar o processo no SO.

## Decisões

### 1. Pause é uma retenção de um Agent ocioso

- **Estado novo `PAUSED`** (`cortex-domain/src/lifecycle.rs`): `READY → PAUSED → READY`, e de `PAUSED` para `STOPPING`, `FAILED` e `CRASHED`. Conta como sessão viva (`has_live_session`): não se edita nem se remove, e Start é um conflito com a remediação "Resume".
- **O processo e a Session continuam vivos.** Nada é suspenso no SO. O Core só não entrega nada ao Agent: nem input do console, nem Task, nem a liberação por ociosidade.
- **Atomicidade com a Session.** `AgentManager::request_pause` roda, sob o lock de mutação, o `hold` da Session (`SessionRegistry::hold_if_idle`, mesmo padrão de `claim_idle_release`) e só então grava `PAUSED`. Um input que começou um turno um instante antes mantém o Agent `READY` e a pausa é recusada (`agent.state_conflict`, "is replying"); um input que chega depois é recusado por `begin_turn`. Se a gravação falha, o `unhold` devolve a Session. `request_resume` grava `READY` e só depois solta a Session, e zera a ociosidade para que um Agent retomado após uma pausa longa não seja liberado na hora.
- **Só estruturado.** Um Agent em terminal recebe as teclas do usuário direto no CLI, o que o Core não pode reter: `agent.pause_unsupported`.
- **Nunca no meio do trabalho.** Um Agent `BUSY` ou com turno rodando é recusado, então o Supervisor (heartbeat), os prazos de Task e o idle monitor não precisam conhecer a pausa. O despachante (`state == READY && idle`), o roteador, `send_to_agent` e o idle monitor já excluem `PAUSED` pelas condições que tinham.
- **Falha e reinício.** O processo morrer pausado leva a `CRASHED` (`on_exit` tenta `PAUSED` também); a recuperação de boot trata `PAUSED` como estado vivo; o desligamento o encerra como qualquer Agent; `PAUSED` persiste em `agents.json`, mas nunca sobrevive ao processo.
- **Superfície.** `pause_agent` e `resume_agent` são casos de uso do desktop (como `restart_agent`) e comandos Tauri. Não há tool MCP: um Agent não pausa outro.

### 2. O papel é parte do registro do Agent

- `AgentRole { Worker (padrão), Orchestrator }` em `cortex-domain/src/agent.rs`, no JSON como `worker` / `orchestrator`, com `#[serde(default, skip_serializing_if = "is_worker")]`: o registro de um Worker é o que sempre foi e `schema_version` não muda. Escolhido na criação; editável enquanto o Agent não tem sessão viva (a mesma regra de qualquer mudança de definição).
- Um Orchestrator exige **runtime que declare `orchestrator_role`** e **modo estruturado**. A checagem roda na criação, na edição e de novo a cada start, e falha sem nunca cair para Worker: `runtime.capability_missing`, `agent.orchestrator_needs_structured`, `mcp.disabled` (sem servidor MCP ele não alcançaria nada).

### 3. A restrição é aplicada em quatro lugares independentes

1. **Política de permissão** (`BasicPermissions`): novo `CallerKind::Orchestrator`. Lê tudo; pode `create_agent`, `update_agent` (nova `Action`, com tool MCP), `start_agent`, `post_message`, `ack_message`; nega todo o resto (`stop_agent`, `interrupt_agent`, `send_to_agent`, `create_objective`, decisões de pessoa...). O papel do chamador é lido uma vez, na autenticação da credencial (`CallContext::agent_role`), e não muda enquanto a Session existe.
2. **Resposta do Core a cada pedido de tool** (`orchestrator_answer`, `approval.rs`): só as tools do servidor MCP do Cortex (`mcp__cortex__*`) são permitidas; qualquer outra (shell, arquivos, web) é negada na hora, sem passar pela avaliação de risco, pelas Decisões Automáticas ou pelo usuário, e fica registrada em Aprovações como decidida por `role`. O papel vem da Session (`SessionEvents`), sem leitura de repositório que pudesse falhar.
3. **O adapter do runtime**: a capability `orchestrator_role` (padrão: não suportada). O Claude Code inicia a sessão com `--tools ""` (nenhuma tool nativa), `--strict-mcp-config` com o servidor Cortex como único (`${CORTEX_MCP_URL}` e `${CORTEX_MCP_TOKEN}` são expandidos pelo CLI a partir do ambiente, então a credencial nunca fica na linha de comando) e a carta do papel em `--append-system-prompt`. Codex e OpenCode recusam o papel em `start`. A suíte de contrato de runtime ganhou duas verificações.
4. **O despachante** nunca oferece uma Task a um Orchestrator, nem por roteamento nem por atribuição explícita (`task.agent_not_eligible`).

O prompt (a carta) só explica o papel e o que fazer quando um worker falha; nada depende dele.

### 4. O que um Orchestrator pode fazer, e onde

- Cria **só Workers** (nunca outro Orchestrator, para o papel não se espalhar), **só no próprio projeto** (outro projeto responde `project.not_found`, como as leituras já faziam, SEC-001), e configura e inicia só Agents do próprio projeto. Não altera papéis.
- Recebe e envia mensagens pelo Message Bus (ADR 0025). Como a entrega é por consulta, um worker ocioso vê a mensagem no próximo turno. A checagem de `request` com `action` agora julga o leitor pelo papel real dele.
- Não recebe skills (não tem como ler os arquivos).

### 5. Interface

- Menu de contexto próprio (`AgentContextMenu`), em `document.body`, mantido dentro da janela (`placeMenu`), com ícones, acessível por teclado, que fecha com Escape, clique fora, roda do mouse, resize, perda de foco e Tab. Cada linha vem de `agentMenu(agent, work, pending)`, que dá o motivo de cada linha desabilitada.
- Resultado de cada comando em `FeedbackProvider`/`FeedbackStack` (limitado a 4 mensagens, com expiração), não nos `Notices`, que são das preferências de notificação. `AgentsProvider` passou a devolver o resultado de cada comando (`CommandOutcome`).
- Remove abre `ConfirmDialog` (o foco começa em Cancel). O botão de duas etapas do verso do card continua como era.
- "Set orchestrator role" nos diálogos de criação e edição, com o motivo quando o runtime não suporta; o botão Pause do verso do card deixou de ser um espaço reservado.

## Alternativas descartadas

- **Pausar depois do turno** e **congelar a árvore de processos no SO** (as outras duas opções oferecidas ao usuário). A primeira exige um estado intermediário e uma marca que sobreviva a corridas com Stop e crash; a segunda é código só de Windows que não se testa fora dele, exige que o Supervisor e os prazos de Task parem de contar, e uma pausa longa pode derrubar a conexão aberta do CLI com a API.
- **Restringir só por prompt.** Um modelo ignora o prompt; por isso há quatro travas independentes.
- **Deixar o orchestrator ler arquivos (`Read`/`Glob`/`Grep`).** O pedido é só coordenar e gerir Agents; `Read` seria auto-aprovado pelo CLI e nem passaria pelo Core.
- **Deixar o orchestrator criar orchestrators ou agir em outros projetos**: escalada de privilégio sem ganho.
- **Acordar workers ociosos quando chega uma mensagem.** É a decisão 9 do ADR 0025 e o objetivo do WIT-22 (colaboração nativa); não é duplicado aqui.
- **`Caller::Agent` carregar o papel.** Obrigaria a mudar cerca de 17 padrões; o papel vai em `CallContext`.

## Limites e riscos

- **Só o Claude Code declara `orchestrator_role`**, porque é o único adapter que manda cada pedido de tool ao Core. Codex (sandbox somente leitura) e OpenCode (nega o que pede aprovação) recusam o papel até poderem garantir o mesmo.
- **Não verificado de ponta a ponta com um modelo real e o app instalado**: a sessão de Claude Code com o servidor MCP do Cortex rodando no Windows. Verificado contra o CLI 2.1.316 instalado: `--tools ""` faz o `system/init` listar `tools: []`; `--strict-mcp-config --mcp-config` deixa só o servidor `cortex`, com `${VAR}` expandido do ambiente (visto em `mcp_status`); o turno completa. O servidor apontava para uma porta fechada, então nenhuma chamada de tool do Cortex foi feita.
- **Sem teto de Agents criados por um orchestrator.** O limite efetivo são os slots de processo (`resources.max_active_processes`) para os que estão rodando; os registros em `CREATED` não são limitados.
- **Entrega por consulta**: o orchestrator só lê a caixa em um turno que ele recebe (do usuário). Sem o WIT-22, uma mensagem de worker espera esse turno.
- **A pausa não interrompe nem protege trabalho em andamento**, por desenho: ela é recusada enquanto há turno.
- **Um agente de terminal não pode ser pausado nem ser orquestrador.**

## Evidência

- **Testes novos (Rust):** domínio (transições, `AgentManager` pause/resume com recusas, falhas de gravação, hold da Session, permissões, `orchestrator_answer`, papel no JSON, suíte de contrato); aplicação (criação/edição/start com papel, escopo por projeto, permissões por chamador autenticado de verdade, aprovações, despacho, idle, mensagens, recuperação); adaptadores (argumentos do Claude Code, Codex e OpenCode recusam); MCP (`update_agent`, `role`, referência); persistência real (`agents.json`, reinício); bootstrap (`tests/orchestrator.rs`: fluxo de ponta a ponta por HTTP MCP com a credencial da Session, restrições, reinício, pausa e desligamento); host Tauri (DTO, comandos).
- **Testes novos (UI):** `contextMenu` (39), `menuPlacement`, `feedback`, `orchestratorRole`, `agentActions`, IPC.
- **Mutação:** com `orchestrator_answer` sempre permitindo, e com a política dando tudo ao orchestrator, os testes de ponta a ponta e os unitários falham.
- **Visual:** a UI real, em Chromium, sem erros de console; o menu vira para cima quando não cabe abaixo do ponteiro.
- **Linha de base pré-existente (Linux):** 31 testes de Rust (comportamentos de Windows: DPAPI, registro, caminhos `C:\`, logs de ciclo de vida) e 3 de UI (`agentCardResize`) já falhavam antes e continuam; nenhum teste novo falha e nenhum que passava passou a falhar. Rust (sem o host Tauri, que não compilava na linha de base): 1271 → 1320 passam; com o host, 1380 passam e falha também `preferences_are_kept_beside_the_history…` (inicialização com o Windows, só do Windows). UI: 572 → 661 passam. `cargo clippy` sem avisos novos; `cargo fmt` nos arquivos alterados.

# ADR 0030 — Roteador de modelo KEV-4B, Decisões Automáticas e Settings

- **Status:** aceito e implementado (sessão S13.1 da sprint `Planning/sprint-orquestracao/`, 2026-10-28; issue Linear WIT-14).
- **Data:** 2026-10-28
- **Contexto:** depois da S13 (ADR 0029) o Router escolhe o Agent, mas o modelo de cada turno era o que o Agent tinha na partida, e o Claude Code rodava com `--permission-prompts none`: tudo que pedisse aprovação era negado. O pedido da S13.1 junta três coisas:
  - um roteador local (KEV-4B) que escolhe Opus, Sonnet ou Haiku por Task;
  - permissões decididas por pedido, com fila de aprovação;
  - uma tela Settings de verdade.

  O usuário já tinha decidido o transporte das permissões, a política e a partida com o Windows (memória `cortex-s13-1-decisions`). Uma pergunta (AskUserQuestion) nesta sessão fechou o resto:
  - **pesos e runner do KEV-4B:** os comandos do próprio usuário (`git clone https://github.com/jaredpalmer/kev.git`, `uv sync --extra serve`, `uv run --extra serve python -m kev.serve --run jaredpalmer/kev-4b@v1.0 --port 8008`), com o Cortex lançando o servidor;
  - **baixo risco:** leituras e edições dentro do projeto;
  - **modelo com Decisões Automáticas desligadas:** o Default Model.

## Decisões

### 1. Ordem de escolha do modelo (`model_routing.rs`, domínio)

Só um runtime que declara a capability nova `model_switching` recebe uma decisão. Os outros (Codex, OpenCode) ficam com o próprio modelo e a Execution não grava nada. A ordem:

1. **O modelo da Task** (`Task.model`, novo, opcional) sempre vence.
2. **Decisões Automáticas desligadas:** o Default Model das settings, sem chamar o roteador.
3. **Ligadas e já houve uma tentativa da Task decidida automaticamente:** a retentativa reusa essa decisão (`reused_from`). É uma chamada ao roteador por Task.
4. **Senão, uma chamada ao roteador.** A resposta precisa ser exatamente uma das opções (`Opus`, `Sonnet`, `Haiku`, sem diferenciar maiúsculas), em minúsculas e declarada pelo runtime (`ModelOptions::Fixed`). Senão vale o Default Model, com o código estável do motivo:
   - `router.not_configured`;
   - `router.unavailable`;
   - `router.timeout`;
   - `router.invalid_answer`;
   - `router.unknown_model`.

**O que se grava.** A Execution guarda `model` (`ModelDecision`): o modelo, a origem (`task`, `router`, `default`, `fallback`), o motivo do fallback, o que o roteador respondeu, a latência, `reused_from`, `resolved` (o id que o runtime confirmou) e `decided_at`. É um campo opcional, e `objectives.json` continua no schema 3.

**Validação na criação.**
- Uma Task que nomeia um modelo precisa de um que algum runtime com `model_switching` ofereça. Senão a criação falha com `validation.invalid_objective`.
- O Router exige `model_switching` dessa Task. Um Agent de outro runtime fica excluído com `routing.capability_missing` e `missing: ["model_switching"]` (ADR 0029).

### 2. O pedido ao roteador e a higiene de dados

O pedido é a pergunta `department` do benchmark do usuário (`kev_claude_model_routing_benchmark_30`):
- `type: "choice"`;
- `instructions`: o título e a descrição da Task, redigidos (o `Redactor` da ADR 0020: segredos conhecidos e formatos de token) e cortados em 4.000 caracteres, seguidos da pergunta fixa do benchmark;
- `criteria`: as três descrições do benchmark, literais.

Nada mais da Task vai: nenhum handoff, nenhum arquivo, nenhum caminho.

No fio, o KEV recebe `POST /v1/systemone` com `{"state": "", "model": "kev-latest", "questions": {"department": …}}`. A resposta é `answers.department.choice`.

### 3. KEV-4B lançado pelo Cortex (`router.rs`, infraestrutura)

- **Configuração:** a seção nova `router` do `config.json`, lida só no boot e com `deny_unknown_fields`:
  - `kev_dir`: absoluto, a pasta do checkout;
  - `run`: padrão `jaredpalmer/kev-4b@v1.0`;
  - `port`: padrão 8008;
  - `timeout_ms`: 100 a 120.000, padrão 15.000;
  - `dtype`: `bf16`, `fp16` ou `fp32`, passado como `KEV_DTYPE`;
  - `uv`: absoluto; ausente, o `uv` do `PATH`.

  Sem a seção, o roteador é `NoRouter`, e todo Task automático cai no Default Model com `router.not_configured`.
- **Ciclo de vida:** `KevRouter` roda `uv run --extra serve python -m kev.serve --run <run> --port <port>` na pasta do checkout, num Job Object próprio dentro do Job do Cortex. A saída vai para `logs/kev-serve.log`.
  - Sobe no boot quando as Decisões Automáticas já estão ligadas (`warm_router`), ou quando o usuário as liga (`ModelRouterPort::warm`).
  - Para no shutdown do Core (`RunningCore::shutdown`).
  - A primeira carga baixa e carrega o checkpoint e leva minutos. Até lá o estado é `starting` (sondado com `GET /v1/models`) e as Tasks caem no fallback com `router.unavailable`.
- **Limite de tempo:** a aplicação limita cada chamada pelo `timeout()` do roteador, numa thread própria. Uma resposta tardia é descartada.
- **Chamadas do mesmo round em paralelo:** `models_of` decide os modelos de todas as tentativas reivindicadas antes de instruí-las. O round espera a resposta mais lenta, não a soma.
- **Medição real nesta máquina** (i3-14100F, 16 GB, sem GPU CUDA, `KEV_DTYPE=bf16`): cerca de 40 s por pergunta. Nos três exemplos do benchmark medidos, T01 respondeu Haiku e T08 e T10 responderam Sonnet. Com o timeout padrão de 15 s, toda Task cai em `router.timeout`. Quem quiser o roteador nesta máquina precisa de `timeout_ms` de uns 60.000 (ver Limites).

### 4. `set_model` na fronteira do turno

- **Contrato:** `RuntimeSession::set_model(model) -> Option<String>`, só para quem declara `model_switching`. O padrão recusa com `runtime.capability_missing`. O contrato continua na versão 2, como nas outras capabilities acrescentadas.
- **Na orquestração:** depois do claim, de `begin_turn` e da checagem de cancelamento, e antes do `send`, a decisão vai para a sessão. É gravada na Execution com o `resolved`. Se o runtime recusar, a tentativa termina `FAILED` com `runtime.set_model_failed` e o turno nem começa.
- **No Claude Code:** um `control_request` `{"subtype":"set_model","model":…}`, verificado na CLI 2.1.310. A resposta é `{"subtype":"success","response":{"model":"claude-opus-5-5"}}`, ou `subtype: "error"` com o motivo. As respostas de controle (interrupt e set_model) passaram a uma tabela comum de pedidos com payload.

### 5. Permissões por pedido e fila de aprovação

- **Transporte:** o Claude Code passa a `--permission-prompts host --permission-prompt-tool stdio`.
  - Só `--permission-prompts host` não basta: o CLI não envia pedido nenhum e nega a ferramenta ali mesmo ("This command requires approval"), e o agente pede permissão no texto. Achado no primeiro uso real (2026-10-29) e verificado no 2.1.312: com `--permission-prompt-tool stdio` chega o `can_use_tool`, e tanto o allow quanto o deny são respeitados.
  - Cada `control_request` `can_use_tool` (`tool_name`, `input`, `tool_use_id`, `description`, `blocked_path`…) vira `RuntimeEvent::PermissionRequested(ToolRequest)`.
  - `control_cancel_request` vira `PermissionWithdrawn`.
  - A resposta sai por `RuntimeSession::answer_permission`: `{"behavior":"allow","updatedInput":<a entrada inalterada>}` ou `{"behavior":"deny","message"}`.
  - O adapter guarda a entrada de cada pedido aberto e responde uma vez só (`runtime.permission_not_waiting` depois).
  - Capability: `permission_prompts`.
- **Política determinística (`approval::assess`, domínio).** As raízes são a pasta do projeto do Agent.
  - **Alto:**
    - um `blocked_path` da própria CLI;
    - qualquer caminho fora das raízes, depois de resolver `.` e `..`: absoluto, `..\..`, UNC ou `\\?\`;
    - um padrão de Glob que sai da pasta;
    - um comando de shell que nomeia um caminho absoluto de fora;
    - um comando destrutivo, de publicação, de download ou de sistema: `rm -r`, `git push`, `git reset --hard`, `curl`, `iwr`, `iex`, `reg add` e afins.
  - **Baixo:** ferramentas de leitura (`Read`, `Glob`, `Grep`, `LS`, `NotebookRead`, `TodoWrite`) e de edição (`Edit`, `MultiEdit`, `Write`, `NotebookEdit`), com todo caminho dentro das raízes.
  - **Incerto:** o resto: outros comandos de shell, web, MCP, ferramentas desconhecidas, edição sem caminho.
  - Cada risco vem com um código estável (`approval.*`).
- **Fila (`approvals.rs`, aplicação):**
  - Com Decisões Automáticas ligadas, só o baixo risco é permitido na hora (`decided_by: automatic`).
  - Todo o resto espera o usuário, e com elas desligadas tudo espera. A fila publica `approval.requested`.
  - A fila nega:
    - no timeout de 10 minutos (`timeout`, respondendo `deny` à CLI);
    - no fim do turno ou da sessão (`turn_ended`, sem resposta, porque a CLI não espera mais);
    - quando a CLI desiste (`withdrawn`).
- **Mudar a configuração não mexe no que já espera.** Ligar ou desligar não aprova nem descarta nenhum pedido pendente. Isso é testado.
- **Nada de modelo decide permissão.** O roteador não é consultado. Os testes rodam com um roteador que falha e mostram que nada muda.
- **Só o desktop decide.** `list_approvals` e `decide_approval` não são ferramentas MCP: um Agent não aprova o próprio pedido.
- **O planner nega tudo.** O planner da ADR 0021 roda o Claude Code sem ninguém no loop. Ele agora nega todo pedido de permissão na hora, como fazia `none`.

### 6. Settings: o que o Core lê e o que é do usuário

- **Do Core:** Decisões Automáticas e Default Model vivem no registro `settings` do data dir do workspace (`settings.json`, `schema_version` 1, `deny_unknown_fields`).
  - O padrão é desligado e `sonnet`.
  - Arquivo ausente: os padrões.
  - Ilegível ou de outra versão: os padrões, o motivo em `problem` e o log `settings.unreadable`, até salvar de novo.
  - O Default Model precisa estar entre os modelos que os runtimes com `model_switching` declaram (`settings.invalid`).
  - A mudança vale na hora (`SettingsBoard` em memória) e publica `settings.changed`.
- **Do usuário:** as preferências do app vivem em `preferences.json`, ao lado do `workspaces.json`, no data dir padrão. São as três notificações e o workspace padrão.
  - O workspace padrão é validado (absoluto, e vazio ou já um workspace Cortex) e só é aberto no próximo início do app. Salvar nunca troca o workspace que roda.
  - Com `CORTEX_DATA_DIR` fixando o workspace, as preferências ficam só em memória, e a tela diz isso.
- **Iniciar com o Windows:** o valor `Cortex` de `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, com o executável entre aspas.
  - A escrita usa `windows-sys` (feature `Win32_System_Registry`, já habilitada), sem dependência nova.
  - O estado mostrado é lido do registro a cada vez.
  - Os testes usam uma chave própria (`Software\Cortex-tests\…`), apagada no fim, e nunca a `Run` real.

### 7. Tela Settings, tela Approvals e avisos

- **Settings** (item novo em SYSTEM):
  - **My Account:** "Not connected", sem controles.
  - **Automatic Decisions:** o interruptor, o que ele faz nos dois lados, a frase "High-risk actions always need your approval" e o estado do roteador.
  - **Default Model:** um `select` só com os modelos do registro, explicado como distinto da escolha por Task.
  - **Appearance:** "Dark", sem interruptor. Não há tema claro.
  - **Notifications:** três caixas.
  - **Startup:** iniciar com o Windows.
  - **Default workspace folder:** com Save e "Use the default".
  - **Diagnostics:** versão, workspace e pasta de logs, e o botão "Open logs folder", que abre o Explorer. Nenhum segredo aparece.
- **Approvals** (item novo em CORE, com contador): os pedidos pendentes, com ferramenta, resumo redigido, risco, código e Allow/Deny; depois os decididos, com quem decidiu.
- **Avisos dentro do app:** tarefa concluída, tarefa falhou e aprovação pendente, conforme as preferências. Não há notificação do Windows. O aviso de aprovação tem "Review".
- **Tela Tasks:** a linha de cada tentativa mostra o modelo e a origem. O disclosure explica a decisão, com o código do fallback quando houve.

## Alternativas descartadas

- **Chamar o KEV por URL que o usuário mantém.** O usuário escolheu que o Cortex lance o servidor ("Cortex launches"). A URL fica implícita em `127.0.0.1:<port>`.
- **llama.cpp `llama-server`.** O KEV não é um modelo gerativo: é um modelo de decisão com cabeça própria e API `systemone`, servido por `kev.serve` (FastAPI). Os comandos do usuário já dizem como rodá-lo.
- **Mandar a Task inteira (com handoffs e caminhos) ao roteador.** Viola a higiene de dados pedida e muda o que o benchmark mediu.
- **Perguntar ao roteador de novo a cada retentativa.** O pedido diz uma chamada por Task. Reusar também mantém o modelo estável entre as tentativas.
- **Aprovar automaticamente risco incerto, ou deixar o roteador opinar sobre permissões.** O usuário pediu baixo risco apenas e nenhuma saída de modelo autorizando nada.
- **Notificações do Windows (toast).** O usuário pediu avisos dentro do app.
- **Crate `winreg`.** `windows-sys` já estava no workspace com a feature de registro. São três chamadas.

## Limites e riscos

- **O KEV-4B na CPU leva uns 40 s por pergunta.** Com o timeout padrão (15 s) toda Task cai em `router.timeout` nesta máquina. Com 60 s funciona, mas um round com Tasks automáticas espera até esse tempo antes de instruí-las. O round faz as perguntas em paralelo, porém na thread do dispatcher (`shortcut` em `model_routing.rs`).
- **O formato de `can_use_tool` foi lido do binário, não exercitado.** A CLI desta máquina está deslogada (`loggedIn: false`), e uma CLI deslogada nunca chega a usar uma ferramenta. O `set_model` foi verificado ao vivo.
- **A política compara caminhos como escritos.** Uma junction ou um link dentro do projeto que aponte para fora não é visto (`shortcut` em `approval.rs`). Um runtime que declarasse `permission_prompts` e `workspace_isolation` precisaria da worktree nas raízes; nenhum declara.
- **A fila é só em memória.** Um restart do Cortex encerra as sessões e com elas os pedidos.
- **O KEV precisa de TLS para baixar pela primeira vez.** O antivírus desta máquina intercepta HTTPS, e o Python do KEV não confia na raiz dele. O primeiro download foi feito com `SSL_CERT_FILE` apontando para as raízes do Windows exportadas. Depois disso o cache do Hugging Face basta.
- **A seção `router` não foi escrita no `config.json` real do usuário.** Ligar o roteador é colocar `{"router": {"kev_dir": "C:\\Users\\artur\\Projects\\kev", "dtype": "bf16", "timeout_ms": 60000}}` no `config.json` do workspace e reiniciar.

## Evidência

### Testes novos

- **Domínio:**
  - `model_routing.rs` (8): cada opção vira o modelo do runtime; resposta malformada ou não declarada cai no fallback com o código; falha, timeout e ausência do roteador; modelo da Task vence; desligado usa o Default Model sem perguntar; retentativa reusa sem segunda chamada; pedido é o `department` redigido e limitado; nomes de modelo; JSON compatível.
  - `approval.rs` (5): baixo risco dentro do projeto; toda saída do projeto é alto (`..`, absoluto, UNC, `\\?\`, Glob, shell); comando perigoso é alto e outro shell é incerto; web, MCP e desconhecidas são incertas; uma segunda raiz conta.
  - `settings.rs` (3).
  - Capabilities declaradas (1).
- **Aplicação:**
  - `model_routing/tests.rs` (10), pelo dispatcher real: cada resposta chega ao turno (`set_model` antes do `send`, `turn_models`), malformada, falha e timeout caem no fallback, sem roteador, override da Task, desligado, uma chamada por Task nas retentativas, exclusão por `model_switching`, modelo inexistente recusado na criação, `set_model` recusado falha a tentativa antes do turno, runtime sem a capability fica como está.
  - `approvals/tests.rs` (8): ligado e baixo risco permitido na hora (com o roteador falhando); incerto e alto esperam o usuário; desligado tudo espera; tentativas de sair do workspace; timeout nega; fim do turno e desistência; mudar a configuração com pedidos pendentes não aprova nem descarta; id desconhecido, decisão repetida e resumo redigido.
  - `settings/tests.rs` (5): padrões; persistência através de restart; registro ilegível; Default Model fora do registro recusado; sem runtime que troca de modelo.
- **Infraestrutura:**
  - `config.rs` (2);
  - `FileSettings` (1): restart, quebrado, campo desconhecido, outra versão;
  - `preferences.rs` (3);
  - `startup.rs` (2): chave de teste própria, apagada;
  - `router.rs` (5, mais 1 `#[ignore]` real).
- **Adapter Claude Code** (5): `set_model` e a resposta resolvida; `set_model` recusado; `can_use_tool` chega ao Core e a resposta volta uma vez; `control_cancel_request`; pedido malformado.
- **Desktop** (3): JSON de `get_settings` e `update_settings`; aprovações; preferências ao lado do histórico, workspace inválido e sem troca de workspace.
- **UI:**
  - `settings.test.tsx` (7);
  - `approvals.test.tsx` (5): contador, Allow e Deny, aviso com Review, avisos de Task conforme preferências;
  - 7 linhas novas no contrato IPC (`tauriClient.test.ts`).

### Testes ajustados

- Os literais de `TaskDraft` e `CreateTaskRequest` ganharam `model: None`.
- O adapter espera `--permission-prompts host --permission-prompt-tool stdio` e as capabilities novas.
- `agentsStore.test.tsx` conta 6 assinaturas de eventos.
- `sidebar.test.tsx` espera Settings em SYSTEM.
- `docs/reference.md` documenta `model` em `create_objective`, na Task e na tentativa.
- O teste de arquitetura pegou um nome de flag da CLI num comentário do planner, que foi reescrito.

### Execução real do KEV-4B

- **Pelo teste `router::tests::kev_serve_launched_by_cortex_answers_a_benchmark_question`** (`#[ignore]`, `CORTEX_KEV_DIR=C:\Users\artur\Projects\kev`): o Cortex lançou `kev.serve`, esperou `ready`, perguntou a T01 do benchmark e recebeu `Sonnet` em 30,0 s. Ao parar, a porta 8008 ficou livre. Total: 147 s.
- **Antes, à mão, pelo servidor iniciado com os comandos do usuário:** T01 deu Haiku (41,0 s), T08 deu Sonnet (40,5 s) e T10 deu Sonnet (38,8 s).

### Resultados (2026-10-28)

- `cargo test` por crate, `--no-fail-fast`. Tudo passou:
  - domain 389 (373 antes);
  - application 311 (288);
  - infrastructure 182 + 2 + 32 (169 + 2 + 32), 1 ignorado;
  - mcp 69;
  - desktop 54 + 1 (51 + 1);
  - Claude Code 53 (48);
  - Codex 56;
  - OpenCode 73.
- `cargo test -p cortex-bootstrap --lib` com os 18 binários de integração menos `codex` (antivírus): tudo passou.
- UI: `vitest run` com 30 arquivos e 523 testes; `tsc --noEmit` limpo.
- `cargo clippy --workspace --all-targets -- -D warnings`: limpo.
- `rustfmt` nos arquivos tocados (por stdin, sem seguir `mod`): limpo. A exceção é a ordem antiga de `MAX_OUTPUTS_PER_TASK` em `cortex-application/src/lib.rs`, que já estava assim.
- `git diff --check`: limpo.
- **Não feito:**
  - nenhuma execução com o Claude Code de verdade, porque a CLI está deslogada;
  - a tela nova não foi vista na janela real do app, só nos testes de UI.

## Handoff

- **Ligar o roteador nesta máquina:** a seção `router` no `config.json` do workspace (ver Limites), Decisões Automáticas ligadas em Settings, e um reinício do Cortex. A primeira carga leva cerca de 1 minuto.
- **Validar `can_use_tool` de ponta a ponta:** depois de `claude auth login`, uma Task que rode `cargo test` deve aparecer em Approvals.

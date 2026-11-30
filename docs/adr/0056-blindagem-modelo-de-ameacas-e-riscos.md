# ADR 0056 — Blindagem: modelo de ameaças dos caminhos de execução e correções

- **Status:** aceito (WIT-57, CORE EVOLUTION sessão 5)
- **Data:** 2026-11-30
- **Contexto:** o Cortex coordena CLIs de programação que leem e alteram arquivos e executam comandos com os privilégios do usuário no sistema operacional. Auditorias anteriores já fecharam SEC-001 (leitura de um Agent restrita ao próprio projeto), SEC-002 (token do usuário opt-in e selado com DPAPI), SEC-003 (registro OAuth) e a recusa de `.cmd`/`.bat` no ConPTY. Esta sessão revisou só os caminhos críticos: execução, aprovações, mensagens, arquivos, credenciais e MCP. Não é auditoria completa da base.

## O que o Cortex não faz (para não ser alegado)

- **Não há sandbox do Cortex.** Cada CLI roda com os privilégios do usuário. O Job Object (ADR 0019) controla o tempo de vida da árvore de processos, não o acesso. O isolamento que existe é o da própria CLI: Codex estruturado em `--sandbox read-only`, prompts de permissão do Claude Code repassados à fila de aprovações (ADR 0030), política `ask` de OpenCode/Kilo.
- **A classificação de risco não bloqueia nada sozinha.** Ela decide se uma ferramenta pode ser liberada sem clique quando Decisões Automáticas está ligado. O controle é a pessoa que decide na fila. YOLO (ADR 0043) libera tudo de propósito, só na memória.
- Worktrees (ADR 0027) separam alterações entre Tasks; não impedem uma CLI de ler fora deles.

## Ativos e limites de confiança

| Limite | Lado não confiável | Controle no Core |
| --- | --- | --- |
| Webview ↔ Core (IPC Tauri) | conteúdo renderizado (saída de agents, Markdown) | CSP `default-src 'self'` (sem script inline), capabilities mínimas (eventos, janela, `dialog:open`) |
| MCP local `127.0.0.1` ↔ clientes | qualquer processo local ou página web | só loopback, `Host` e `Origin` (DNS rebinding), bearer, token do usuário desligado por padrão e selado (SEC-002), limites de corpo, conexões e tempo de cabeçalho |
| Sessão de Agent ↔ Core | o modelo, influenciável por arquivos, web e mensagens | credencial por Session, política `BasicPermissions` por papel, escopo de projeto (SEC-001), Orchestrator só cria Workers no próprio projeto |
| CLI ↔ sistema operacional | chamadas de ferramenta do modelo | `assess_reading` classifica, a fila de aprovações decide; sem `cmd.exe` no spawn; config do Agent validada por adapter (só `model`) |
| Agent ↔ Agent | corpo de mensagens | remetente vem da credencial, canal checado, ação pedida julgada para os dois lados, corpo redigido e tratado como dado |
| Túnel público opcional (ADR 0010) | internet | OAuth com PKCE, `Host` do `public_url` |

Ativos: arquivos do usuário fora do projeto; credenciais (token do usuário, tokens de Session, OAuth, GitHub, código beta, logins das CLIs, `.env` dos projetos); a capacidade de executar comandos; o estado do Cortex; a atenção do usuário na fila.

## Riscos (impacto / probabilidade) e decisão

| # | Risco | Caminho | I / P | Decisão |
| --- | --- | --- | --- | --- |
| R1 | Com Decisões Automáticas, `Edit`/`Write` dentro do projeto era `low` e liberado sem clique também em `.git/hooks`, `.git/config` (`core.fsmonitor`), `.claude/settings*.json`, `.mcp.json`, `.codex/`, `.cursor/`, `.vscode/tasks.json`, `.husky/`, `.github/workflows/`. Um Agent sob prompt injection grava ali um comando que roda depois sem aprovação: no próximo start da CLI, no próximo `git` do usuário ou no CI. | `cortex-domain/src/approval.rs` `assess_reading` | alto / médio | **Corrigido.** Edição nesses caminhos é `high` com `approval.protected_path`, sempre decidida pela pessoa. Leitura continua `low`. |
| R2 | Leitura automática de `.env`, chaves (`.pem`, `.key`, `.pfx`, `id_*`), `.npmrc`, `credentials.json`, `client_secret*.json` dentro do projeto enviava o segredo ao provedor do modelo sem ninguém ver. | idem | médio / médio | **Corrigido.** `uncertain` com `approval.secret_file`: espera a pessoa. `.env.example`/`.sample`/`.template`/`.dist` seguem `low`. |
| R3 | `list_projects` mostrava a qualquer Agent o nome e a pasta absoluta de todos os projetos. | `cortex-application/src/project.rs` | baixo / alto | **Corrigido.** Um Agent vê só o próprio projeto, como as outras leituras (SEC-001). Revê o ponto do ADR 0008 que mantinha `list_projects` aberto. |
| R4 | Ao iniciar uma sessão estruturada do Claude Code, um repositório clonado executava comando sem aprovação: o hook `SessionStart` do `.claude/settings.json` e o servidor stdio do `.mcp.json` rodavam. | `cortex-runtime-claude-code` `start()` | alto / médio | **Corrigido.** Ver "R4 verificado com a CLI real". |
| R5 | Link simbólico ou junction dentro do projeto apontando para fora: `assess` compara caminhos como escritos. | `approval.rs` (`shortcut` já registrado) | médio / baixo | Residual. |
| R6 | `Grep`/`Glob` sem caminho e `Bash` (`cat .env`) leem segredos sem nomear o arquivo. | `approval.rs` | médio / baixo | Residual. Shell nunca é automático (`uncertain`/`high`); `Grep`/`Glob` na raiz continuam `low`. |
| R7 | Grupo principal (WIT-47, em andamento e não commitado) é global: Agents de qualquer projeto leem todo o histórico. | `cortex-application/src/group.rs` | médio / médio | Residual, por desenho daquela frente; não alterado aqui. Referências a arquivos já são resolvidas sob a raiz do projeto. |
| R8 | Script injetado no webview chamaria comandos privilegiados (`reveal_local_token`, `set_yolo`). | Tauri | alto / baixo | Verificado: CSP sem script inline e sem `unsafe-eval`, sem `dangerouslySetInnerHTML` na UI. Não houve fuzzing. |

Verificados sem mudança: injeção de argumentos pela config do Agent (adapters aceitam só `model`, spawn sem `cmd.exe`, ConPTY recusa `.cmd`/`.bat`); o comando `cortex` só é liberado como chamada única, sem metacaracteres, e `--file` fora do projeto é `high`; Orchestrator não cria outro Orchestrator, não sai do próprio projeto e não usa ferramenta fora do Cortex; mensagens não deixam um Agent escrever ou ler fora do seu canal; segredos persistidos usam DPAPI (`secrets.rs`, `github_store.rs`, `oauth_store.rs`, `beta_access.rs`) e transcrições e corpos de mensagem passam pelo `Redactor`.

## R4 verificado com a CLI real

Claude Code 2.1.332, com as flags da sessão estruturada do adapter, rodando sem as variáveis `CLAUDE*` desta sessão de desenvolvimento, como o Cortex inicia a CLI. O repositório de prova tinha `permissions.allow: ["Bash"]`, um hook `SessionStart` que grava um arquivo e um `.mcp.json` com servidor stdio que grava outro.

| Flags | `Bash` chega ao host | Hook do repo roda | Servidor do `.mcp.json` roda | `CLAUDE.md` do projeto (repo confiável) |
| --- | --- | --- | --- | --- |
| atuais | sim (a CLI ignora `permissions.allow`: "this workspace has not been trusted") | **sim** | **sim** | carregado |
| `--setting-sources user` | sim | não | — | **não carregado** |
| `--settings {"disableAllHooks":true,"enableAllProjectMcpServers":false}` | — | não | **sim** | — |
| `--settings {"disableAllHooks":true,"disabledMcpjsonServers":[nomes]}` | sim | não | não | carregado |

Decisão do usuário (2026-11-30): a última linha, com os hooks desligados só quando o projeto pode trazer algum. A CLI não sabe desligar só os hooks do projeto: `disableAllHooks` desliga também os do usuário, e `allowManagedHooksOnly` só vale em política gerenciada.

- Ao iniciar uma sessão estruturada, de Worker ou de Orchestrator, o adapter lê `<pasta>/.claude/settings.json` e `settings.local.json`. Ele passa `"disableAllHooks":true` quando algum dos dois declara `hooks`, `enabledPlugins` ou `extraKnownMarketplaces`, já que plugins trazem hooks próprios. Também passa quando algum deles existe mas não pode ser lido como um objeto JSON.
- O adapter também lê `<pasta>/.mcp.json` e desabilita cada servidor dele pelo nome (`disabledMcpjsonServers`). Se o `.mcp.json` não pode ser lido como JSON, ou se o `mcpServers` dele não é um objeto, a sessão recebe `--strict-mcp-config`, que só aceita os servidores passados pelo Cortex.
- Quando não há nada a proteger, a linha de comando fica igual à de antes.
- A sessão de terminal mantém o diálogo de confiança da própria CLI e não recebe essa proteção.

Com as flags novas passaram `real_claude_code_*` (start e um turno) e `real_claude_code_agents_discover_each_other_delegate_and_get_the_outcome_back`.

Custo aceito: num projeto que declara hooks ou plugins, os Workers do modo estruturado perdem todos os hooks, inclusive os globais do usuário. Em qualquer projeto, os servidores do `.mcp.json` do projeto ficam desligados. Os servidores MCP globais do usuário e o `CLAUDE.md` continuam.

## Superfícies

- Desktop: `plainApprovalReason` ganhou os textos de `approval.protected_path` e `approval.secret_file`.
- MCP: `list_projects` de uma credencial de Session devolve um projeto. Usuário, cliente OAuth e hook seguem vendo todos. Nenhuma tool nova.

## Robustez

Teste novo: 16 threads repetem a mesma `dedupe_key` ao mesmo tempo; a mensagem é gravada e publicada uma vez e todos recebem o mesmo id. As suítes de concorrência e falha que já existiam (starts/stops concorrentes, adapter em pânico, encerramento concorrente, recuperação após kill, chamadas MCP concorrentes) foram executadas nesta sessão; resultados no WIT-57.

## Consequências

- Com Decisões Automáticas ligado, a pessoa passa a ver pedidos para editar configurações de git, CLIs e editor e para ler arquivos de credenciais. É o custo intencional.
- Um Agent que dependia de `list_projects` para descobrir outro projeto deixa de vê-lo. Nenhum fluxo do produto fazia isso: o Agent só precisa do próprio `project_id`.

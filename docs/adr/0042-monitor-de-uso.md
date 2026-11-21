# ADR 0042 — Usage Monitor: o que resta de cada CLI, só com dados que a CLI informa

- **Status:** proposto; implementado, **não compilado nem testado em Rust** (ver "Verificação").
- **Data:** 2026-11-17
- **Revisão 2026-11-21 (ADR 0047):** o monitor também soma o que os turnos dos agents do Cortex usaram, como os adaptadores informam. Os limites continuam vindo só das interfaces das CLIs.
- **Revisão 2026-11-21 (ADR 0051):** entram Cursor, Kilo e Antigravity. O indicador por CLI continua no rodapé da barra lateral (ADR 0044, seção 7) e a página Workspace > CLI usage mostra os detalhes. OpenCode e Kilo ganham uma janela estimada, sempre rotulada `(est.)`.
- **Contexto:** o Cortex mostra quanto resta de cada CLI de agente: limites de sessão, cota semanal ou mensal e horário de reset. Os dados vêm de interfaces das CLIs ou do serviço de uso que a própria CLI usa, sem API paga. A única estimativa é a janela `(est.)` do ADR 0051. Quando a CLI não informa, a tela diz `Unavailable`.
  - Fora deste ADR: alertas, histórico de uso, uso por agente ou por tarefa, e qualquer decisão do orquestrador baseada em cota.

## Diagnóstico (conferido nesta máquina em 2026-11-17)

| CLI | O que existe | O que não existe |
| --- | --- | --- |
| Codex 0.166 | `codex app-server` (stdio) responde `account/rateLimits/read` com `usedPercent`, `windowDurationMins` e `resetsAt`, usando o login que o Codex já tem. Leitura de ~1 s, sem gastar cota | — |
| Claude Code 2.1.325 | O **status line** oficial recebe `rate_limits.five_hour` e `.seven_day` (`used_percentage`, `resets_at`) a cada mensagem de uma sessão interativa. O `stream-json` emite `rate_limit_event`, mas só depois de uma chamada ao modelo | Nenhum comando que leia o limite sem modelo: `claude -p "/usage"` **chama o modelo**, não é local |
| OpenCode 2.2.7 | `opencode stats --json` conta tokens e custo das sessões locais | Limites, cota e reset: o OpenCode não pergunta aos provedores |

## Decisões

### 1. Cada CLI tem um leitor independente; nenhum número é inventado

`UsageSource` (porta do domínio) lê uma CLI e devolve `UsageReading` ou `UsageUnavailable` (código, motivo, dica e comando para copiar). Um percentual fora de 0–100 ou um reset que não é data (milissegundos no lugar de segundos) é **descartado**, nunca ajustado. O que sobra de uma leitura quando uma janela já recomeçou (`resets_at` passou) também é descartado: o número deixou de ser verdade.

- **Codex:** inicia `codex app-server` por uma leitura, envia `initialize`, `initialized` e `account/rateLimits/read` de uma vez, e encerra a árvore de processos assim que a resposta chega. O Cortex **não abre `auth.json`**. Sem login ChatGPT o servidor recusa e o Cortex mostra o motivo e `codex login`.
- **Claude Code:** só o status line informa. No início, o Cortex instala uma ponte que guarda **somente** `rate_limits` e a hora em `claude-statusline.json`, sem rede e sem imprimir nada, e configura o `statusLine` preservando o comando anterior. O número mostra a hora em que foi escrito, fica `stale` depois de 10 minutos e perde a janela que já recomeçou.
- **Cursor:** não há API pública de cota na CLI; o próprio Cursor Agent usa `DashboardService/GetCurrentPeriodUsage`. O leitor consulta esse serviço com o `accessToken` já guardado em `%APPDATA%\Cursor\auth.json`, após consultar o status da CLI. O token fica em memória apenas para a requisição HTTPS, sem ser gravado nem logado pelo Cortex. O retorno real fornece os percentuais, janela e reset; como a rota é interna, uma mudança do Cursor pode exigir ajuste.
- **Kilo:** `kilo profile --json` informa o saldo real do gateway. Os modelos gratuitos têm o limite documentado de 200 requisições por hora por IP, que nenhuma API devolve: a janela `1h (est.)` conta as requisições da última hora no histórico local (`kilo db`, ADR 0051).
- **Antigravity:** no início, o Cortex instala a ponte de status line documentada, configura o `statusLine` preservando o comando anterior, e grava apenas as cotas que a própria CLI envia (cada bucket com o seu nome, ADR 0051).
- **OpenCode:** `opencode --standalone api get /api/experimental/usage/limits` lê cotas Go e orçamentos de workspace quando existentes; `opencode stats --json --days 7 --standalone` informa o consumo local (tokens e custo). Sem plano Go, a janela `Today (est.)` compara as requisições de hoje com as 100 por dia documentadas para um modelo gratuito (ADR 0051).

### 2. Rejeitadas

- **Sonda ativa com Haiku** (`claude -p --model haiku` e ler o `rate_limit_event`): funciona sem configurar, mas gasta cota da assinatura a cada leitura, dispara os hooks da pessoa e cria transcrições. Escolha da pessoa em 2026-11-17: ponte do status line.
- **Endpoint OAuth de uso do Claude** com o token de `.credentials.json`: não é interface documentada, e o token do Claude Code não é do Cortex para chamar outro serviço. Também violaria "não duplicar autenticação".
- **Estimar a cota a partir das transcrições locais** (ccusage): é consumo, não limite; o monitor não soma tokens para adivinhar o que resta.
- **Capturar `rate_limit_event` das sessões dos agentes do Cortex:** acoplaria o monitor aos agentes.

### 3. Cache e atualização no serviço, não na UI

`UsageMonitor` (aplicação) guarda uma entrada por fonte. `snapshot()` responde do cache e **nunca espera uma CLI**: a fonte cujo cache venceu é lida numa thread própria, uma leitura por vez por CLI. `refresh()` força a leitura. Tempos: Codex 5 min (fresco por 15), Claude Code 10 s (arquivo; fresco por 10 min), OpenCode 15 min (fresco por 30). Uma leitura que falha **mantém a anterior** com o motivo ao lado (`note`) e marca `stale` pela idade; uma fonte que falha ou entra em pânico não afeta as outras. Com uma janela já recomeçada, uma nova leitura vence, no mínimo 60 s depois da anterior. O motivo de uma falha é registrado uma vez por causa (`usage.read_failed`, sem o motivo) e nada que o leitor cita da CLI passa de uma linha curta.

### 4. Independente de agentes e sessões

O monitor não é caso de uso do `CortexApi`: não depende da fase do Core, de Agent, Session nem de evento do barramento, e responde também com zero agentes. Mora em `RunningCore::usage()` porque o executável de cada CLI vem de `runtimes.<id>.executable` do `config.json` do workspace: o leitor pergunta ao adaptador do runtime (`health().executable`, `setup().probe_environment`) em vez de procurar a CLI por conta própria. A UI só pergunta ao cache: `usage_snapshot` a cada 30 s (2 s enquanto alguma CLI não tem resposta), nada com a janela oculta, e `refresh_usage` no botão Refresh.

### 5. Mudança nas portas

`CommandSpec` ganhou `stdin: Vec<String>`: linhas escritas na entrada do comando, que **fica aberta** até o fim dele (um servidor que responde não pode ver o fim da entrada antes de responder). Vazio mantém o comportamento anterior (sem entrada). Só o Codex usa.

## Interface

Rodapé da barra lateral (ADR 0044, seção 7): um botão com um indicador por CLI — nome, medidor do que resta na janela mais apertada e o número (`5h 76%`, arredondado **para baixo**), `Unavailable` ou `Checking…`, e `stale` quando antigo. O medidor só fica na cor de falha abaixo de 15%, e o número diz o mesmo. O clique abre cada janela com o que resta e o reset, o plano, o consumo, o motivo e o comando copiável, e o botão Refresh.

Workspace > CLI usage: um card por CLI, primeiro as que têm janelas, da mais gasta para a menos gasta. Cada card reúne todas as janelas da CLI, o saldo e o consumo quando a CLI os fornece, a base de uma estimativa e o motivo quando não há leitura. A tela não espera pelas CLIs e mantém leituras antigas marcadas como `stale`.

## Verificação

- **Verificação histórica:** domínio (7 testes), UI (18 testes novos + suíte inteira: só `agentCardResize` falha, já registrada como quebrada), protocolo do Codex, script da ponte, saída do `opencode stats --json` e `rate_limit_event`.
- **Escrito, não compilado:** `cortex-application` (monitor + 12 testes), `cortex-infrastructure` (3 leitores + teste de `stdin` em `commands.rs`), `cortex-bootstrap` e o desktop (DTO, comandos). O Kaspersky bloqueou o `build-script-build.exe` do `generic-array` (falso positivo heurístico, como o do ADR 0009) e nenhum crate que depende de `sha2` compila até a pessoa restaurar o arquivo ou excluir `target\` do antivírus.
- **Pendente de confirmação real:** a unidade de `unifiedWindows.utilization` do `rate_limit_event` (0,43 = 43%?) não foi usada; o Cortex lê só `rate_limits.*.used_percentage` do status line, que a documentação define como 0–100. Um snapshot do status line de uma sessão interativa real ainda não foi observado.
- **Verificação 2026-11-21 (ADR 0051):** `crates/cortex-bootstrap/tests/usage_real.rs` leu as seis CLIs reais pela montagem de produção, sem chamada de modelo, e cada uma mostrou ao menos uma janela.

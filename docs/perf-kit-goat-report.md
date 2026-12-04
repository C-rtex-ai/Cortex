# Relatório: performance do Cortex (kit GOAT) e ciclo de vida dos agentes

Data: 2026-11-08. Issue: [WIT-31](https://linear.app/withcortex-ai/issue/WIT-31/performance-do-cortex-landing-e-app-checklist-goat-31-itens-2-alvos).
Branch: `perf/kit-goat`, 7 commits sobre `13a5ca7`, no worktree `C:\Users\artur\AppData\Local\Temp\kilo\perf-kit-goat`.
Nada foi enviado (push) nem publicado (deploy). Este arquivo não está versionado.

## 1. Baseline e resultado final

### Landing (`apps/landing`)

Medição no navegador (Browser pane), build local de produção, servidor de verificação com cabeçalhos de cache, cache frio a cada execução. Não é Lighthouse: nenhuma ferramenta foi instalada.

| Métrica | Baseline (`13a5ca7`) | Final (`perf/kit-goat`) |
|---|---|---|
| Requisições a terceiros, desktop | 4 (fonts.googleapis.com, unpkg.com ×2, API do beta) | 1 (API do beta) |
| Requisições a terceiros, mobile | 1 (fonts.googleapis.com) | 0 |
| Imagem principal, desktop (DPR 1) | 202 KB (`fig-agents@2x.webp`) | 72 KB (`fig-agents-1280.webp`) |
| Bytes visíveis ao navegador, desktop | 511 KB (15 pedidos) | 652 KB (16 pedidos) ¹ |
| Bytes visíveis ao navegador, mobile | 286 KB (7 pedidos) | 240 KB (9 pedidos) ¹ |
| Tamanho total do `dist/` | 1.629.036 B (38 arquivos) | 2.001.654 B (46 arquivos) ² |

¹ Recursos de outra origem sem `Timing-Allow-Origin` aparecem com 0 byte. O React (142 KB, no unpkg) e os arquivos do Google Fonts ficam fora da conta. Por isso o total visível sobe no branch: ele passa a incluir React e as três fontes próprias (179 KB). A comparação exata depende do tamanho dos arquivos do Google Fonts, que o navegador não expõe para outra origem. Não foi medida.

² O `dist/` cresce porque React e fontes agora são copiados para o build. O que o visitante baixa é o número da linha anterior.

Não medido: LCP, INP, rede lenta (Slow 4G), CPU limitada.

### App desktop (`apps/desktop/ui`, `vite build`)

| Métrica | Baseline | Final |
|---|---|---|
| JS de entrada | 847,29 kB (235,33 kB gzip) | 509,91 kB (149,88 kB gzip) |
| JS sob demanda (`TerminalView`, xterm) | — | 338,60 kB (85,84 kB gzip) |
| CSS de entrada | 90,08 kB | 85,58 kB |

Runtime do app (CPU, memória, tempo de resposta do núcleo): não medido. O projeto não expõe métrica de runtime, e o item 18 está em FALTA.

## 2. Auditoria (31 itens × 2 alvos)

Status: **OK**, **FALTA**, **NÃO SE APLICA**, **NÃO CONSEGUI VER**. "Feito" = implementado e commitado.

### Landing

| # | Item | Status | Evidência | Impacto | Esforço |
|---|---|---|---|---|---|
| 01 | skeleton | NÃO SE APLICA | Página estática. O beta tem estados `loading \| ok \| error` (`public/beta/beta.js:230`), sem skeleton | baixo | — |
| 02 | imagens WebP e tamanho | OK, feito (`d18e40b`, kilo) | Hero 202 KB → 72 KB (desktop, DPR 1); logo PNG 51 KB → WebP | alto | feito |
| 03 | chamadas duplicadas | OK, feito (`d620b20`, kilo) | Sem nova busca do HTML no boot. Com cache: 16 pedidos, cada recurso uma vez | médio | feito |
| 04 | debounce | NÃO SE APLICA | Sem busca, autocompletar ou salvamento automático | — | — |
| 05 | paginação | NÃO SE APLICA | Sem listas que crescem. A busca do docs carrega o índice sob demanda (`apps/docs/src/search.js:15`) | — | — |
| 06 | CDN | OK | Produção responde `server: cloudflare` (Cloudflare Pages) | — | — |
| 07 | tarefas lentas fora da requisição | FALTA (decisão) | O beta envia o e-mail dentro da requisição (`supabase/functions/beta/email.ts:62`, timeout 8 s). Tirar do caminho muda o que o usuário recebe quando o envio falha | médio | médio |
| 08 | N+1 | NÃO SE APLICA | Sem consultas em loop | — | — |
| 09 | compressão | OK | Produção: `content-encoding: br` | — | — |
| 10 | cache de dados | NÃO SE APLICA | O estado do beta é consultado a cada uso | — | — |
| 11 | dependências não usadas | OK (parcial) | `jsdom` é usado pelo Vitest (`vitest.config.js:4`); React e ReactDOM são o runtime do canvas; `@fontsource-variable/*` são copiados para `public/fonts`. `depcheck` não foi rodado | baixo | — |
| 12 | timeouts em APIs externas | OK | `public/beta/beta.js:257-258` (AbortController com `REQUEST_TIMEOUT_MS`); `email.ts:62` (8 s); `supabase/functions/beta/index.ts:51,66` (10 s) | — | — |
| 13 | streaming de IA | NÃO SE APLICA | A landing não chama IA | — | — |
| 14 | atualização otimista | NÃO SE APLICA | Sem ações de dados simples | — | — |
| 15 | lazy e prioridade | OK, feito (`f584f92`, kilo) | Preload da hero com `fetchpriority` alta (`index.html:21`). Lazy das demais: não reconferido linha a linha | médio | feito |
| 16 | requisições paralelas | OK | O beta busca status e instalador em promessas separadas (`statusPending`, `installerPending`) | baixo | — |
| 17 | índices | OK | `supabase/migrations/20261014220000_beta_registration.sql:94-119`: índices nas chaves estrangeiras e nos filtros de `participants` e `verification_codes`. `EXPLAIN` não executado | — | — |
| 18 | rastreamento de requisições lentas | NÃO SE APLICA | Sem backend próprio; logs ficam no Supabase | — | — |
| 19 | região do servidor | NÃO CONSEGUI VER | Supabase → Project Settings → General (projeto `eooxtbkemotkrgvalman`) | — | — |
| 20 | renderização prévia | OK | Páginas estáticas; docs pré-gerados (`scripts/build-docs.mjs`) | — | — |
| 21 | terceiros depois da página | OK, feito (`3ddc9ea` kilo; `1f2f78d`) | React local (`vendor/`); `support.js` com `defer` (`index.html:9`). Terceiros no desktop: 4 → 1 | médio | feito |
| 22 | JS dividido por página | FALTA | `support.js` (71 KB) e `beta.js` (46 KB) carregam em toda visita à página inicial. Dividir exige mexer no runtime do canvas | baixo | alto |
| 23 | virtualização | NÃO SE APLICA | Sem listas longas | — | — |
| 24 | select só das colunas usadas | NÃO SE APLICA | Sem `select('*')` na edge function (grep) | — | — |
| 25 | pool de conexões | NÃO SE APLICA | A edge function usa a API REST do Supabase, sem conexão direta ao Postgres | — | — |
| 26 | re-renders | NÃO SE APLICA | Landing estático; o runtime do canvas não foi medido | — | — |
| 27 | cache-control | FALTA (depende de deploy) | Produção: HTML `max-age=0, must-revalidate`; imagens `max-age=14400`; `/assets/*` com hash sem `immutable`. Proposta na seção 6 | baixo | baixo |
| 28 | várias instâncias | NÃO SE APLICA | Cloudflare Pages e Supabase gerenciados | — | — |
| 29 | fontes próprias e poucos pesos | OK, feito (`fba010c`) | Google Fonts removido; três fontes variáveis próprias (179 KB). Mobile: `h1` em Archivo 800, largura 62%, verificado | médio | feito |
| 30 | monitoramento de usuários reais | DECISÃO | Não instalado, por privacidade do projeto | — | — |
| 31 | celular e rede lenta | NÃO CONSEGUI VER | Seção 7 | — | — |

### App desktop

| # | Item | Status | Evidência | Impacto | Esforço |
|---|---|---|---|---|---|
| 01 | skeleton | FALTA (decisão) | Há textos "Loading agents…" (`AgentGrid.tsx:56`), "Loading tasks…" (`TaskTable`), "Loading…" (`ApprovalsView.tsx:86`, `CollaborationSection.tsx:224`), sem skeleton. Muda a aparência | baixo | médio |
| 02 | imagens | NÃO SE APLICA | UI em SVG. Único raster: `logo.png` (51 KB no bundle) | baixo | baixo |
| 03 | chamadas duplicadas | NÃO MEDIDO | Saída lida por cursor a cada 500 ms, só enquanto o agente produz (`src/state/useAgentOutput.ts:7,18-20`) | — | — |
| 04 | debounce | NÃO SE APLICA | Nenhum campo de busca que dispare chamadas ao núcleo | — | — |
| 05 | listas e limites | OK | Saída aparada (`src/state/agentsReducer.ts:132`); console e mini-terminal com `slice` (`AgentConsole.tsx:54`, `MiniTerminal.tsx:25`); notificações com `MAX_NOTICES` | — | — |
| 06 | CDN | NÃO SE APLICA | App local (Tauri) | — | — |
| 07 | trabalho pesado fora da UI | OK | Comandos Tauri com `spawn_blocking` (`apps/desktop/src-tauri/src/state.rs:154,339,390`) | — | — |
| 08 | N+1 local | NÃO SE APLICA | Sem banco. A lista de agentes lê o trabalho em memória, um por agente (`crates/cortex-mcp/src/tools.rs:1604`). Não medido | — | — |
| 09 | compressão | NÃO SE APLICA | IPC local | — | — |
| 10 | cache de dados | NÃO SE APLICA | Os dados já estão em memória no núcleo | — | — |
| 11 | dependências não usadas | NÃO MEDIDO | `depcheck` não foi rodado | — | — |
| 12 | timeouts em chamadas externas | OK | `crates/cortex-infrastructure/src/router.rs:34,213,238,305-306` (timeout de conexão e de leitura configuráveis); `crates/cortex-cli/src/lib.rs:33-34` (5 s para conectar, 60 s para resposta) | — | — |
| 13 | streaming da saída | FALTA (decisão) | A UI lê por polling (500 ms) porque o núcleo não envia push (ADR 0003, comentário em `useAgentOutput.ts:34`). Trocar por push muda o núcleo | médio | alto |
| 14 | atualização otimista | PARCIAL | Há estado de comando pendente (`AgentsProvider`, `runCommand`), mas as ações esperam o núcleo. Otimista mudaria o comportamento | — | — |
| 15 | lazy de imagens | NÃO SE APLICA | Sem imagens fora da tela | — | — |
| 16 | requisições paralelas | OK | Os providers buscam em efeitos independentes | baixo | — |
| 17 | índices | NÃO SE APLICA | Armazenamento em arquivos (`crates/cortex-infrastructure/src/storage.rs`), sem SQL | — | — |
| 18 | tempo por etapa no log | FALTA | `run_use_case_as` (`crates/cortex-application/src/lib.rs:673-698`) não registra duração. Não feito: é decisão de volume de log | baixo | baixo |
| 19 | região do servidor | NÃO SE APLICA | Sem servidor | — | — |
| 20 | renderização prévia | NÃO SE APLICA | SPA local | — | — |
| 21 | terceiros | OK | `apps/desktop/ui/index.html` não tem recurso externo | — | — |
| 22 | JS dividido | OK, feito (`5d82b1b`) | xterm carrega só para agente em modo terminal. JS de entrada 847 → 510 kB | alto | feito |
| 23 | virtualização | OK | Listas pequenas e limitadas (item 05). O terminal tem o scrollback do xterm | — | — |
| 24 | select só das colunas | NÃO SE APLICA | Sem banco | — | — |
| 25 | pool de conexões | NÃO SE APLICA | Sem Postgres | — | — |
| 26 | re-renders | PARCIAL, não feito | `api` já é memoizado (`AgentsProvider.tsx:301`), mas recalcula a cada mudança de `state`: qualquer evento de agente re-renderiza todos os consumidores. Corrigir exige contextos separados por fatia (refactor). Não medido | médio | alto |
| 27 | cache-control | NÃO SE APLICA | Sem servidor HTTP | — | — |
| 28 | várias instâncias | NÃO SE APLICA | Um processo local por design | — | — |
| 29 | fontes | OK | `@fontsource` (própria); woff2 vem primeiro e woff só entra como fallback | — | — |
| 30 | monitoramento | NÃO SE APLICA | Sem telemetria, por desenho | — | — |
| 31 | hardware modesto | NÃO CONSEGUI VER | Seção 7 | — | — |

## 3. O que foi corrigido (commits em `perf/kit-goat`)

| Commit | Item | O que mudou | Antes → depois |
|---|---|---|---|
| `d18e40b` | 02 (kilo) | Imagens WebP no tamanho exibido | Hero 202 KB → 72 KB (desktop, DPR 1) |
| `f584f92` | 15 (kilo) | Preload da imagem principal | Preload presente |
| `d620b20` | 03 (kilo) | Sem nova busca do HTML no boot | — |
| `3ddc9ea` | 21 (kilo) | React e ReactDOM do próprio domínio | Terceiros do desktop: 2 (unpkg) → 0 |
| `fba010c` | 29 | Fontes próprias, sem Google Fonts; `vendor-assets.mjs` gera em `public/` antes de dev e build | Terceiros de fontes: 1 → 0; dev sem 404 |
| `1f2f78d` | 21 | `support.js` com `defer` | Texto idêntico (8416 caracteres nas duas versões); +5 elementos no DOM, que são os preloads |
| `5d82b1b` | 22 | xterm carregado sob demanda | JS de entrada 847 → 510 kB (gzip 235 → 150 kB) |

Corrigido durante o trabalho: o kilo deixou React e fontes copiados só para `dist/`, no pós-build. Com isso `npm run dev` devolvia 404. `fba010c` corrige e troca `vendor-runtime.mjs` por `vendor-assets.mjs`.

Desfeito antes do commit: vendorar o Babel (3,1 MB). O Babel não é carregado na página inicial (`public/support.js:1200`), então não havia ganho.

## 4. REVERTIDOS

Nenhum item revertido no histórico.

## 5. Pulados e por quê

- **NÃO SE APLICA**: está na tabela, com o motivo.
- **FALTA, não feito**: landing 07 (decisão), 22 (esforço alto), 27 (depende de deploy); app 01 (decisão), 13 (arquitetura), 14 (muda comportamento), 18 (volume de log), 26 (refactor).
- **NÃO CONSEGUI VER**: landing 19 e 31; app 31.

## 6. SQL/DDL pendente

Nenhum DDL executado. Nenhum índice novo sugerido: os índices existentes cobrem as chaves estrangeiras e os filtros do beta (`supabase/migrations/20261014220000_beta_registration.sql:94-119`).

Para conferir sem alterar dados: `EXPLAIN ANALYZE` nas consultas do beta, pelo painel do Supabase.

Proposta de `_headers` para o item 27. Não aplicada. Validar a sintaxe no deploy, comparando `curl -sI` antes e depois:

```
/assets/*.js
  Cache-Control: public, max-age=31536000, immutable
/assets/*.css
  Cache-Control: public, max-age=31536000, immutable
/vendor/*
  Cache-Control: public, max-age=604800
/fonts/*
  Cache-Control: public, max-age=604800
```

Os arquivos sem hash em `public/assets/` (logos, SVGs) ficam fora do `immutable`, de propósito.

## 7. Testes manuais

**Landing**

1. Chrome, DevTools → Network → "Slow 4G", com cache desabilitado. Abrir `/` e `/mobile.html`. Esperado: o único domínio externo é a API do beta; as fontes vêm do próprio domínio; a imagem principal aparece antes do resto.
2. Lighthouse (aba Lighthouse, mobile), antes e depois. Comparar com `main`.
3. Enviar o formulário do beta com rede lenta. Conferir se aparece o estado de carregamento e, se a chamada passar de 8 s, uma mensagem de erro legível.

**App**

1. Abrir um agente em modo terminal pela primeira vez. O terminal deve aparecer sem tela em branco, porque o chunk carrega sob demanda.
2. Sessão longa: iniciar um agente, pedir uma tarefa longa e observar CPU e memória do processo do Cortex por 30 minutos. Rolar a saída do console com muita saída.
3. Hardware modesto: mesmo roteiro.

## 8. Pendências de decisão

1. Landing 07: mover o envio do e-mail do beta para depois da resposta (por exemplo `EdgeRuntime.waitUntil`). Muda o que acontece quando o envio falha.
2. Landing 27: aplicar `_headers` e medir depois do deploy.
3. Landing 22: pré-compilar o canvas para tirar o runtime do Babel. Baixa prioridade, porque o Babel não é carregado hoje.
4. Landing 30 e app 30: monitoramento de usuários. Não instalado.
5. App 01: skeletons. Muda a aparência.
6. App 13 e 26: push de saída do núcleo e contextos por fatia. Refactor.
7. App 18: duração por caso de uso no log.
8. Git: mesclar `perf/kit-goat` em `main`? O worktree do kilo está em `AppData\Local\Temp`: sugiro movê-lo para dentro do projeto antes de qualquer limpeza.
9. Conflito: WIT-24 (checklist jurídico da landing) mexe em `index.html` e `mobile.html`, os mesmos arquivos do branch.

## 9. Tarefa 2: ciclo de vida dos agentes, mensagens e delegação

### Diagnóstico

- **Caminho da mensagem**: `send_to_agent_as` (`crates/cortex-application/src/runtime.rs:153-172`) → `deliver_input` (`runtime.rs:178-227`) → `begin_turn` (`crates/cortex-domain/src/session.rs:591-651`) → `runtime.send`.
- **Suíte Rust antes de qualquer mudança**: 1566 testes passam, 0 falham, 13 ignorados. Os ignorados são os testes com CLIs reais.
- **Testes com CLIs reais** (`cargo test ... -- --ignored`; Claude Code 2.1.319, codex-cli 0.166.0, opencode v2.2.5):
  - Claude Code, um turno: passa em 9,6 s, com resultado devolvido.
  - Codex: falha em 6 s com `runtime_error`: "You've hit your usage limit … try again at Nov 17th, 2026". É limite de uso da conta, não defeito do Cortex.
  - OpenCode: falha em 3,8 s com `runtime_error`: "Free usage limit reached". É o modelo gratuito sem cota.
  - Nos dois casos o Cortex registrou o turno como falho, com causa e mensagem. Não houve erro silencioso.
- **Delegação**: `delegate_task` (`crates/cortex-application/src/collaboration.rs:994-1157`) cria uma tarefa no orquestrador. Quem a executa é o despachante: `round` → `claim` → `instruct` (`crates/cortex-application/src/orchestration.rs:1420-1514`). Há testes para delegação com retorno ao solicitante, cancelamento, cadeia com limite de três agentes, dois agentes em paralelo e falha durante a execução.
- **UI**: o card mostra `READY · replying` durante um turno manual (`apps/desktop/ui/src/components/AgentCard.tsx:94-96`). Depois de uma falha, a fase vira "Turn failed" (`apps/desktop/ui/src/workPhase.ts:58`), e o feed mostra "Turn failed" (`Feed.tsx:250`).

Conclusão: não encontrei defeito reproduzível no caminho de mensagem e execução. O relato "fica IDLE e não processa" é compatível com cota esgotada. Hipótese a confirmar pelo dono: o agente volta a READY e a falha aparece só na fase e no feed.

### Três pontos que não batem com a especificação (precisam de decisão)

1. **Estado durante turno manual.** O ciclo de vida fica `READY` (com `work.turn = running`), e não `BUSY`/`RUNNING`. É o desenho atual: `BUSY` significa que o agente hospeda uma tentativa de Task (ADR 0011). Mudar isso bloqueia mensagens de acompanhamento, que hoje o CLI enfileira, e altera mais de vinte testes. Recomendo manter e deixar o estado visível no card.
2. **Falha de turno não muda o estado.** O agente continua `READY`; só a fase e o feed mostram a falha. Opções: mostrar um aviso no card, ou manter.
3. **Mensagem para agente não unido, ou em projeto sem colaboração.** `post_message_as` aceita e grava a mensagem (`crates/cortex-application/src/messages.rs:129-154`, sem checar colaboração). Mas `wake_idle_agents` (`crates/cortex-application/src/collaboration.rs:1239-1327`) só acorda agentes unidos (`is_joined`, `collaboration.rs:908-914`) de projetos com colaboração habilitada. O remetente recebe sucesso. O destinatário não é acordado: a mensagem espera até o próximo turno dele, quando entra como aviso de caixa de entrada (`inbox_notice`). Opções: recusar com erro explícito, ou acordar mesmo assim.

### O que mudou

- `crates/cortex-bootstrap/tests/codex.rs` e `opencode.rs`: o helper `failure_of` mostra a causa e a mensagem do `session.turn_failed`. O teste do Codex agora falha na hora, e não depois de 180 s. O núcleo não foi alterado.
- Essas duas edições estão no worktree principal (`main-elrd0v`), sem commit. `rustfmt --check` passa nos dois arquivos.

### Não feito

- Nenhuma mudança de ciclo de vida, mensageria ou delegação. Depende das decisões 1 a 3.
- O teste real de delegação entre agentes (`collaboration_real.rs`) não foi rodado: leva vários minutos e consome cota do Claude Code.
- `graft/.graph/wiring.json` aparece modificado no worktree principal. É cache regenerado pela ferramenta do graft; não faz parte do trabalho.

### Ação do dono antes de mexer no código

Verificar a cota: Codex (limite até 17/11/2026) e OpenCode (modelo gratuito). Enquanto isso, as execuções reais desses dois runtimes vão falhar.

## 10. Método

- Medição com `performance` do navegador (Browser pane) e contagem de pedidos em servidor de verificação (`node`, arquivo local, nada instalado globalmente).
- O servidor de verificação responde com cabeçalhos de cache de produção. Com `no-store`, o navegador repete pedidos de recursos com preload, o que não acontece em produção.
- Dependências novas no `package.json` da landing (devDependencies): `react` 18.3.1 e `react-dom` 18.3.1 (commit do kilo) e `@fontsource-variable/archivo`, `inter` e `jetbrains-mono`. O app não ganhou dependência.
- Commits com mensagem `perf(<alvo>): item NN — <nome>` e trailer `Co-Authored-By` conforme a configuração do ambiente.

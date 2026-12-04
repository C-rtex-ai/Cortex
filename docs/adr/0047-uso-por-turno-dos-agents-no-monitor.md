# ADR 0047 — Uso por turno dos agents no Usage Monitor

- **Status:** aceito; implementado e verificado (WIT-40).
- **Data:** 2026-11-21
- **Contexto:** o pedido "Usage monitor com Claude Code" mandava ler uso e custo do evento `result` do stream-json e expô-los "pelo mesmo caminho dos outros runtimes". Esse caminho não existia: nenhum adaptador expunha uso por turno, e o Usage Monitor (ADR 0042) lê cada CLI por conta própria, longe dos agents (ele rejeitou "capturar `rate_limit_event` das sessões dos agentes"). Em 2026-11-21 a pessoa escolheu: o adaptador informa tokens e custo de cada turno, o Core soma por runtime em memória desde que abriu, e o bloco do runtime no monitor mostra a soma. Este ADR revisa o ADR 0042 só nesse ponto: os limites continuam vindo apenas das interfaces das CLIs.

## Fatos conferidos (Claude Code 2.1.329, CLI real)

- O `result` traz `usage`, `modelUsage` e `total_cost_usd`. Num processo persistente (`--input-format stream-json`), `usage` é do turno, mas `modelUsage` e `total_cost_usd` **somam todos os turnos do processo**: dois turnos deram `total_cost_usd` 0,011645 e depois 0,015471, e `cacheCreationInputTokens` 58214 e depois 75265.
- `modelUsage.*.costBasis` é `"list"`: o custo é a preço de lista calculado pela CLI, não o que a assinatura cobra.
- Antes desta mudança o adaptador descartava tudo isso. O Codex ignora `turn.completed.usage` e o OpenCode descarta `usage_update`.

## Decisões

1. **Contrato de domínio.** `RuntimeEvent::Usage(TurnUsage { input_tokens, output_tokens, cost_usd: Option<f64> })`, uma vez por turno, logo antes do `TurnEnded`, e só de um runtime que conta. `input_tokens` inclui os tokens em cache (entrada, leitura e criação de cache): é tudo o que o modelo leu. Nada é estimado: custo que a CLI não dá é `None`. Por causa do `f64`, `RuntimeEvent` deixou de ser `Eq` (continua `PartialEq`).
2. **Adaptador do Claude Code.** Os totais vêm de `modelUsage`, somado sobre os modelos, e de `total_cost_usd`. A parte do turno é a diferença para o `result` anterior do mesmo processo. Totais menores indicam contadores reiniciados, e então contam inteiros. Depois de um turno sem custo, a parte de custo do seguinte é desconhecida (`None`). Um `result` sem `modelUsage` não gera evento. Turnos que falham ou são interrompidos também informam.
3. **Soma no Core.** `SessionEvents` repassa o evento a `UsageMonitor::record_turn(runtime_id, usage)`, que vem por `ApiDependencies.usage`. A soma fica em memória, por runtime, desde a criação do monitor (início do Core). Nada é gravado, então nenhum formato salvo muda. A soma do custo vira `None` quando algum turno veio sem custo, porque uma soma parcial pareceria inteira.
4. **Superfícies.** `RuntimeUsageDto.agents` traz `{ since, turns, input_tokens, output_tokens, cost_usd }`. O bloco do runtime mostra "Cortex agents since 10:32: 117k in · 8 out · $0.02 at list price", ou "cost unavailable" sem custo, qualquer que seja o estado dos limites da CLI. Um runtime sem `UsageSource` é somado, mas não aparece. Cline, Cursor e Antigravity vão precisar de uma entrada no monitor quando chegarem.

## Verificação

- Testes que falharam antes do código: adaptador (2), aplicação (3: soma por runtime, custo ausente e o caminho sessão → monitor), DTO do desktop e UI (2).
- `cargo test`: `cortex-runtime-claude-code --lib` 64 ok, `cortex-domain --lib` 544 ok, `cortex-application --lib` 523 ok, `cortex-desktop --bin` (usage) ok. `cortex-bootstrap`: lib, agents, lifecycle e runtime ok. O teste `architecture` falha antes e depois desta mudança, em `crates/cortex-infrastructure/src/usage/opencode.rs` (`--json`), arquivo que esta mudança não toca.
- UI: `usage.test.tsx` + `usageFormat.test.ts` 20 ok; suíte inteira 1162 ok (69 arquivos); `tsc --noEmit` limpo. Conferido também no navegador, com o `FakeCore`: o bloco do Claude Code, com limites `Unavailable`, mostra a linha "Cortex agents since …".
- CLI real: `cargo test -p cortex-bootstrap --test runtime real_claude_code_completes_a_turn_and_reports_its_result -- --ignored` (haiku) passou com `AgentsUsage { turns: 1, input_tokens: 59652, output_tokens: 4, cost_usd: Some(0.0119322) }`.

## Fora deste ADR

- Uso por turno do Codex (`turn.completed.usage`, sem custo) e do OpenCode (`usage_update`): eles informam, mas o pedido não os incluiu.
- Histórico, persistência entre aberturas do Cortex e divisão por agent ou por tarefa.

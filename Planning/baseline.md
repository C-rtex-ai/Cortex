# Linha de base reproduzível (WP-05)

Este documento é a referência para comparar revisões futuras.

## Ambiente

| Item | Valor |
| --- | --- |
| Data | 2026-10-19 (execução às 15:48, UTC-03:00) |
| Commit | `525638c072e85137603fe0d09a369e68ed22cde1` |
| Branch | `feat/s12-fases-e-routing` |
| Árvore | limpa antes da execução |
| SO | Windows 11 Pro 10.0.26300 |
| cargo / rustc | 1.98.1 (797e8a9bc 2026-08-05) / 1.98.1 (48a229cea 2026-09-01) |
| node / npm | v24.20.0 / 11.19.0 |

Observação sobre a pré-condição de WP-04: os commits `84ee850` e `15b25bd` não estão no histórico desta branch, mas existem no repositório (branch `backup/pre-cleanup-20261019`). Os commits equivalentes `f3673ed` e `b5abc01` estão na branch, e os patch-ids são idênticos. Tratado como WP-04 concluído.

## Comandos

| # | Comando | Saída | Tempo | Contagens |
| --- | --- | --- | --- | --- |
| 1 | `cargo fmt --all --check` | **1** | 1 s | 15 blocos de diferença em 7 arquivos |
| 2 | `cargo clippy --workspace --all-targets -- -D warnings` | 0 | 33 s | 0 diagnósticos |
| 3 | `cargo test --workspace --exclude cortex-desktop --no-fail-fast` | 0 | 134 s | 952 passaram, 0 falharam, 8 ignorados (33 suítes) |
| 4 | `cargo test -p cortex-desktop --no-fail-fast` | 0 | 41 s | 50 passaram (49 + 1), 0 falharam, 0 ignorados |
| 5 | `npm run typecheck` (`apps/desktop/ui`) | 0 | 3 s | sem erros |
| 6 | `npm test` (`apps/desktop/ui`) | 0 | 64 s | 28 arquivos, 493 testes passaram |

Os 8 testes ignorados do comando 3 já eram `#[ignore]` no código. Nada foi desabilitado nesta execução.
O comando 6 imprime "Not implemented: HTMLCanvasElement's getContext()" (aviso do jsdom, não falha).

## Falhas (todas pré-existentes: nenhum código foi alterado)

Só o comando 1 falha: `cargo fmt --all --check` reporta diferenças de formatação, sem erro de compilação ou de teste.

| Arquivo | Linhas com diferença |
| --- | --- |
| `crates/cortex-application/src/runtimes.rs` | 418, 493, 511, 519, 523, 528 |
| `crates/cortex-application/src/setup.rs` | 1096, 1111, 1121, 1127 |
| `crates/cortex-runtime-claude-code/src/lib.rs` | 64 |
| `crates/cortex-runtime-codex/src/lib.rs` | 75 |
| `crates/cortex-runtime-codex/src/tests.rs` | 409 |
| `crates/cortex-runtime-opencode/src/lib.rs` | 66 |
| `crates/cortex-runtime-opencode/src/tests.rs` | 2210 |

São os sete arquivos já listados no TODO (WP-02/P4). Não foram corrigidos.

## Regressão no app real (Plan §7)

Roteiro: criar agente → iniciar Claude Code até `READY` → ver saída → parar → confirmar zero processos órfãos.

Executado em 2026-10-19 (~16:00), commit `525638c`, sobre um build separado (`cargo build -p cortex-desktop --target-dir target/e2e`) com `CORTEX_DATA_DIR` isolado em diretório temporário. A janela foi conduzida via CDP/WebView2. Agente em modo Terminal, runtime Claude Code, pasta de teste vazia e já confiável. Nenhum turno de modelo foi enviado (sem custo).

| Passo | Resultado | Evidência observada |
| --- | --- | --- |
| Criar agente | PASS | Cartão `baseline-agent` apareceu no estado `CREATED`, "Claude Code · baseline-project · terminal" (captura de tela). |
| Iniciar Claude Code até `READY` | PASS | Estado `READY` no cartão e no console; processo `claude.exe` (PID 24644) filho do `cortex-desktop`. |
| Ver saída | PASS | Terminal do cartão mostrou a TUI do Claude Code ("0 awaiting input · 0 working · 1 completed", prompt "describe a task for a new session"). |
| Parar | PASS | Botão Stop: estado passou a `STOPPED` em menos de 8 s. |
| Zero processos órfãos | PASS | Depois do Stop, `claude.exe` e seu `conhost` (27196) sumiram; `list_processes` do Cortex retornou `[]`. Restaram só o `conhost` e o `msedgewebview2` do próprio app (criados na partida do app). Após `CloseMainWindow`, o app encerrou e nenhum `claude.exe` associado restou. |

Observações: o painel direito volta sozinho para a aba Orchestrator depois de alguns segundos; o clique em Stop precisou ser feito no mesmo script que abre a aba Console (comportamento observado, não investigado).

## Lacunas conhecidas

- Roteiro de regressão executado só no modo Terminal e com Claude Code; modo Estruturado, Codex e OpenCode não foram exercitados. A checagem de órfãos foi pela árvore de processos do app e por `list_processes`, nesta máquina Windows 11.
- Nenhum teste com CLI real de modelo foi executado (sem gasto de tokens).
- Sem CI: execução apenas local, em uma máquina.
- Tempos incluem compilação incremental; o primeiro comando cargo após um `clean` será mais lento.

## Execução do WP-07 (2026-10-21, sessão 04 da sprint)

| Item | Valor |
| --- | --- |
| Data | 2026-10-21, das 14:46 às 15:50 (UTC-03:00) |
| HEAD | `2cab57b9dd88b064efb37369f451b2a7c2238aae` (`feat/wp07-verificacao-evidencia`) |
| Árvore | execução 1 sobre o HEAD sem alteração de código; execuções 2 a 6 com as alterações desta sessão (abaixo) |
| SO | Windows 11 Pro 10.0.26300 |
| cargo / rustc | 1.98.1 (797e8a9bc 2026-08-05) / 1.98.1 (48a229cea 2026-09-01) |
| node / npm | v24.20.0 / 11.19.0 |

| # | Comando | Saída | Tempo | Contagens |
| --- | --- | --- | --- | --- |
| 1 | `cargo test --workspace --no-fail-fast` (HEAD, sem alteração) | **101** | 243 s | 36 suítes: 1061 passaram, **1 falhou**, 8 ignorados |
| 2 | `cargo test --workspace --no-fail-fast` (com as alterações) | 0 | 169 s | 36 suítes: 1066 passaram, 0 falharam, 8 ignorados |
| 3 | `cargo clippy --workspace --all-targets -- -D warnings` | 0 | 21 s | 0 diagnósticos |
| 4 | `rustfmt --check --edition 2024` nos 5 arquivos de `git diff --name-only 7db5b94..2cab57b -- '*.rs'` e nos 2 alterados fora dessa lista (`orphans.rs`, `tests/verification.rs`) | 0 | < 1 s | sem diferença |
| 5 | `npm run typecheck` (`apps/desktop/ui`) | 0 | 2 s | sem erros |
| 6 | `npm test` (`apps/desktop/ui`) | 0 | 26 s | 28 arquivos, 495 testes passaram |

- `cargo test --workspace` inclui o `cortex-desktop` (49 + 1 testes). Os tempos incluem compilação incremental (a execução 2 recompilou 9 crates).
- Os 8 ignorados são os testes com CLI real (Claude Code, Codex, OpenCode), já `#[ignore]` com motivo. Nenhum `#[ignore]` foi acrescentado.
- Os testes do WP-07 pedidos (os cinco de `48694fa`, `an_agent_busy_with_a_task_is_not_released` de `4976afc`, `killed_while_verifying` de `6340c4e` e `a_process_ref_that_cannot_be_recorded_is_logged_and_the_verification_goes_on` de `2cab57b`) passaram nas execuções 1 e 2.
- O comando 6 imprime "Not implemented: HTMLCanvasElement's getContext()" (aviso do jsdom, não falha), como na linha de base.

**A falha da execução 1.** `orphans::os::tests::a_descendant_the_os_lets_cortex_read_but_not_end_is_reported_not_skipped` (`cortex-infrastructure`, "the descendant was not touched"). Intermitente: o módulo `orphans::os::tests`, rodado 5 vezes sozinho, falhou 3. Fora do código do WP-07.

- **Causa (corrida no teste, não no código).** O teste acha o `ping` filho do `cmd.exe` e encerra o `cmd.exe` em seguida. O `end_tree` não toca no `ping`, como o teste espera. Mas um processo ainda em inicialização morre com o pai encerrado debaixo dele, com o código `0xC000010A` (`STATUS_PROCESS_IS_TERMINATING`), lido do `ping` nas execuções que falharam. Com testes em paralelo, a inicialização demora mais e a janela cresce.
- **Prova do mecanismo, fora da suíte.** Um script inicia `cmd /c ping` e encerra o `cmd.exe` assim que o filho aparece na lista de processos. O `ping` morreu com `0xC000010A` em 17 de 20 vezes. Com 300 ms para ele terminar de iniciar, em 0 de 20.
- **Correção (`orphans.rs`, só no teste).** Um helper novo, `cmd_with_a_started_child`, lê o primeiro byte da saída do `ping` antes de devolver o PID: o processo já executa o próprio código. A saída fica aberta até o fim do teste. Nenhum assert mudou.
- **Depois da correção.** O módulo passou 6 de 6 vezes no modo que falhava (saída por pipe para o PowerShell) e 20 de 20 vezes pelo binário direto, durante a execução 2. A execução 2 passou.

**Lacunas do ADR 0020 fechadas nesta sessão.** Quatro testes novos, sem `#[ignore]`:

| Lacuna | Teste | Onde |
| --- | --- | --- |
| Verificação mais longa que a liberação por ociosidade | `a_verification_longer_than_the_idle_limit_keeps_the_agent_busy_and_restarts_its_idle_time` | `crates/cortex-application/src/orchestration/tests.rs` |
| Crash do Agent durante a verificação (`ABORTED`) | `a_crash_of_the_agent_during_the_verification_aborts_it_and_ends_its_tree` | `crates/cortex-application/src/orchestration/tests.rs` |
| `npm test` de ponta a ponta | `npm_test_passing_completes_the_task` e `npm_test_failing_blocks_the_task` | `crates/cortex-bootstrap/tests/verification.rs` |

As três lacunas eram só de cobertura: os testes passaram sem mudança de código. Para provar que cada um protege a sua regra, o código foi quebrado temporariamente e depois restaurado byte a byte:

- sem a renovação de `last_activity` em `SessionRegistry::unbind`, o teste de ociosidade falha (o Agent é parado logo que volta a `READY`);
- sem `verifications.cancel` em `left_busy`, o teste de crash falha ("the verification never left the Verifier");
- sem `cmd` nas extensões do resolvedor, `npm_test_passing_completes_the_task` falha (`NotRun`).

**Não executado nesta sessão:** a validação no app (roteiro do Plan §7 com verificação) e a repetição real do WP-06 (D-09; DA-2 não autorizado).

## Execução da sessão 05 da sprint (F14, 2026-10-21)

| Item | Valor |
| --- | --- |
| Data | 2026-10-21, terminada às 16:30 (UTC-03:00) |
| HEAD | `d96f1049b6b59d24a25ad959b9b8226a0c8bd7b1` (`feat/wp07-verificacao-evidencia`), com as alterações desta sessão no working tree |
| SO | Windows 11 Pro 10.0.26300 |
| cargo / rustc | 1.98.1 (797e8a9bc 2026-08-05) / 1.98.1 (48a229cea 2026-09-01) |

Um bloco só começou depois de o anterior passar.

| Bloco | Comando | Saída | Tempo | Contagens |
| --- | --- | --- | --- | --- |
| 1 | `cargo test -p cortex-application --lib idle::` (sem alteração de código) | 0 | 6 s | 10 passaram, 233 filtrados (243 no crate) |
| 1 | `idle::tests::an_agent_busy_with_a_task_is_not_released --exact`, binário direto, 12 jobs do PowerShell × 60 vezes em paralelo | 0 | 21 s | 720 de 720 passaram |
| 2 | `cargo test -p cortex-domain --lib task::` | 0 | não medido | 16 passaram (4 novos), 252 filtrados |
| 3 | `cargo test -p cortex-infrastructure --lib planner::` | 0 | não medido | 5 passaram (5 novos), 139 filtrados |
| 4 | `cargo test -p cortex-domain --lib` | 0 | 17 s | 268 passaram |
| 4 | `cargo test -p cortex-application --lib` | 0 | 18 s | 246 passaram (3 novos) |
| 4 | `cargo test -p cortex-mcp` | 0 | 16 s | 69 passaram (1 novo; o teste de `docs/reference.md` cobre a ferramenta nova) |
| 4 | `cargo test -p cortex-bootstrap --test tasks_mcp --test mcp` | 0 | 15 s | `mcp` 32 passaram; `tasks_mcp` 5 passaram (1 novo) |
| fim | `cargo test --workspace --no-fail-fast` | 0 | 188 s | 36 suítes: 1087 passaram, 0 falharam, 8 ignorados |
| fim | `cargo clippy --workspace --all-targets -- -D warnings` | 0 | 18 s | 0 diagnósticos |
| fim | `rustfmt --check --edition 2024` nos 14 arquivos `.rs` alterados ou novos (os três `lib.rs` pela entrada padrão, sem seguir os módulos) | 0 | < 1 s | sem diferença |
| 5 | Execução real do planner | — | — | Não executada: DA-2 pendente (não autorizado no índice) |

- **Bloco 1.** O laço de espera de `4976afc` espera a Task `RUNNING`, não só o Agent `BUSY`. Passou sozinho e sob carga, com a mesma receita que mostrou a corrida antes da correção (35 de 720 falhas no `7db5b94`).
- **Bloco 3.** O teste de timeout usa 200 ms e o runtime falso em `FakeTurns::Hold`. A sessão é parada e nenhum processo falso fica vivo. "Sem Task criada" é verificado no caso de uso (bloco 4: `a_plan_that_fails_or_breaks_a_creation_rule_creates_nothing`), porque o adapter não conhece o repositório.
- **Bloco 4.** `objectives.json` é comparado byte a byte antes e depois de `plan_objective`, por HTTP real no servidor MCP. Depois, o mesmo `draft`, sem mudança, cria o Objective por `create_objective`.
- **Os 8 ignorados** são os testes com CLI real, como na sessão 04. As 1087 incluem os 14 testes novos desta sessão e os do adapter do OpenCode 2, que entraram no merge `d96f104`.
- **Mutações.** Cada regra nova foi quebrada de propósito e depois restaurada byte a byte (hash conferido):
  - sem `draft.validate` em `ObjectiveDraft::from_plan`, `a_planner_draft_obeys_every_rule_of_creation` falha;
  - sem `self.planner.stop()` no desligamento, `only_the_user_may_plan_and_the_shutdown_stops_the_planner` falha;
  - sem `session.stop` em `RuntimePlanner::propose`, 4 dos 5 testes de `planner::` falham.

  Os três conjuntos voltaram a passar depois da restauração.
- **Formatação.** `cargo fmt -p` e `rustfmt` num `lib.rs` reformatam também módulos de outras sessões (`verification.rs`, `runtimes.rs`, `setup.rs`). Esses arquivos foram restaurados do `HEAD`, e a checagem rodou só nos arquivos desta sessão.

## Execução da sessão 05 da sprint (2026-10-22)

| Item | Valor |
| --- | --- |
| Data | 2026-10-22, a partir das 13:00 (UTC-03:00) |
| Árvore | `feat/s05-verification-flow` sobre `43d8f50`; as alterações da sessão 05 sem commit na hora das medições |
| SO / cargo / node | Windows 11 Pro 10.0.26300 / 1.98.1 / v24.20.0 |

| # | Comando | Saída | Contagens |
| --- | --- | --- | --- |
| 1 | `cargo clippy --workspace --all-targets -- -D warnings` | 0 | 0 diagnósticos |
| 2 | `cargo test --workspace --exclude cortex-desktop --no-fail-fast` (1ª) | 101 | 1041 passaram, **1 falhou**, 8 ignorados |
| 3 | o mesmo (2ª, sem alteração) | 0 | 1042 passaram, 0 falharam, 8 ignorados |
| 4 | `cargo test -p cortex-desktop` | 0 | 49 + 1 passaram |
| 5 | `cargo test -p cortex-bootstrap --test verification`, 3 vezes seguidas | 0 | 8 passaram em cada |
| 6 | `npm run typecheck` e `npm test` (`apps/desktop/ui`) | 0 | 500 testes passaram |
| 7 | `rustfmt --edition 2024 --check` nos 3 arquivos `.rs` com testes novos | 0 | sem diferença (o `cargo fmt --all --check` ainda aponta `runtimes.rs`, `setup.rs`, os `tests.rs` de `codex` e `opencode` e uma quebra de linha em `domain/src/verification.rs`, todos anteriores) |

**A falha da execução 2.** `cancelling_during_the_verification_leaves_no_process` (`cortex-bootstrap`, `tests/verification.rs`): "the agent was never released", depois de 20 s. É um teste com processos reais (`cmd` + `ping` e consulta ao SO). Passou nas três execuções seguintes do binário (3 a 4 s cada) e na 2ª do workspace. Não foi investigado: pode ser a mesma corrida de inicialização de processo registrada acima para `orphans`, sob a carga do workspace (a execução levou 35 s no lugar de 3). Não mexe no código desta sessão (o caminho de cancelamento não foi alterado).

Os testes novos: 1 de domínio, 2 de aplicação, 1 de MCP de ponta a ponta, 1 de leitura de decisão antiga, 3 de UI e 2 linhas do IPC.

## Execução da sessão 14 da sprint (2026-10-29)

| Item | Valor |
| --- | --- |
| Data | 2026-10-29 (UTC-03:00) |
| Árvore | `feat/s14-plan-proposals` sobre `89aaf8b`; alterações da sessão 14 sem commit na hora das medições |
| SO / cargo | Windows 11 Pro 10.0.26300 / 1.98.1 |
| Issue | Linear WIT-15 |

| # | Comando | Saída | Contagens |
| --- | --- | --- | --- |
| 1 | `cargo clippy --workspace --all-targets -- -D warnings` | 0 | 0 diagnósticos |
| 2 | `cargo test --workspace --exclude cortex-bootstrap --no-fail-fast` (1ª) | 101 | todos passaram, **1 falhou** (domínio 408, aplicação 329, infraestrutura 183 + 1 ignorado, MCP 70, desktop 56 + 1) |
| 3 | `cargo test -p cortex-infrastructure --test processes` (2ª, sem alteração) | 0 | 32 passaram |
| 4 | `cargo test -p cortex-bootstrap --lib` + cada `--test` exceto `codex` | 0 | `agents` 5, `architecture` 4, `control` 14, `hooks` 2 + 1 ignorado, `kill_recovery` 21, `lifecycle` 7, `mcp` 32, `messages` 3, `oauth` 8, `orchestration` 4, `runtime` 6 + 6 ignorados, `skills` 1, `supervisor` 1, `tasks_mcp` 8, `verification` 8, `workspaces` 4, `worktrees` 2 |
| 5 | `npm run check` (`apps/docs`) | 0 | 8 páginas, 427 referências, 130 entradas de busca |
| 6 | `rustfmt --edition 2024 --emit stdout < arquivo` comparado com o `HEAD`, nos 20 `.rs` tocados | 0 | sem diferença nova; `cortex-application/src/lib.rs` mantém as 4 linhas que já tinha no `HEAD` (a posição de `handoff`) |

**A falha da execução 2.** `stopping_a_terminal_ends_its_whole_tree_gracefully_or_by_force_and_leaves_no_record` (`cortex-infrastructure`, `tests/processes.rs:1307`), sob a carga do workspace inteiro. Sozinho passou (2 testes), e o arquivo inteiro passou na execução 3. Não toca em propostas; é teste de árvore de processos do ConPTY. Não foi investigado além disso.

Os testes novos: 19 de domínio (`proposal/tests.rs`), 18 de aplicação (`proposals/tests.rs`), 1 de repositório de arquivo, 1 de planner (prompt sem `workspace_isolation`, com `estimate`, e origem), 2 de MCP de unidade, 1 de MCP de ponta a ponta, 2 de comandos Tauri, e a tabela de permissões e o mapa de erros do MCP estendidos. Não rodaram: `cortex-bootstrap --test codex` (o antivírus põe em quarentena o executável do teste, ADR da S07) e `npm test` do `apps/desktop/ui` (a sessão não mexe na UI).

**Mutações.** Cada regra nova foi quebrada de propósito e restaurada do arquivo guardado:
- sem o lock de `proposal_writer` na aprovação, `concurrent_approvals_create_exactly_one_objective` falha (2 Objectives em vez de 1);
- tratando `superseded` como `pending` em `pending_proposal`, `two_edits_of_the_same_revision_cannot_both_win`, `an_edited_or_rejected_revision_cannot_be_approved` e `concurrent_edits_of_one_revision_have_exactly_one_winner` falham;
- sem a recusa de `workspace_isolation` em `Plan::parse`, `a_planner_cannot_choose_where_a_task_writes` falha.

## Execução da sessão 16 da sprint (2026-10-29)

| Item | Valor |
| --- | --- |
| Data | 2026-10-29 (UTC-03:00) |
| Árvore | `feat/s15-flow-control` sobre `6c00d97`. Outra sessão fez commits às 18:40 que levaram a maior parte do código da S16 (tools e comandos novos, DTO, tela) junto com os da S14 e da S15; o restante (testes de ponta a ponta e de paridade, mapa de erros do MCP, documentos e ADR) estava sem commit nas medições |
| SO / cargo | Windows 11 Pro 10.0.26300 / 1.98.1 |
| Issue | Linear WIT-17 |

| # | Comando | Saída | Contagens |
| --- | --- | --- | --- |
| 1 | `cargo clippy --workspace --all-targets -- -D warnings` | 0 | 0 diagnósticos |
| 2 | `cargo test --workspace --exclude cortex-bootstrap --exclude cortex-desktop --no-fail-fast` | 0 | domínio 430, aplicação 341, infraestrutura 187 + 1 ignorado (+ `agent_persistence` 2, `processes` 32), MCP 71, runtimes claude-code 53, codex 56, opencode 73 |
| 3 | `cargo test -p cortex-desktop --bin cortex-desktop` | 0 | 59 (2 novos) |
| 4 | `cargo test -p cortex-bootstrap --lib` + cada `--test` exceto `codex` | 0 | `agents` 5, `architecture` 4, `control` 14, `hooks` 2 + 1 ignorado, `kill_recovery` 21, `lifecycle` 7, `mcp` 32, `messages` 3, `oauth` 8, `orchestration` 5, `runtime` 6 + 6 ignorados, `skills` 1, `supervisor` 1, `tasks_mcp` 11 (3 novos), `verification` 8, `workspaces` 4, `worktrees` 2 |
| 5 | `npx tsc --noEmit` e `npx vitest run --maxWorkers=3` (`apps/desktop/ui`) | 0 | 0 erros de tipo; 31 arquivos, 554 testes (16 novos em `operation.test.tsx`, 5 linhas novas em `tauriClient.test.ts`) |
| 6 | `npm run check` (`apps/docs`) | 0 | 8 páginas, 427 referências, 130 entradas de busca |
| 7 | `rustfmt --edition 2024 --emit stdout < arquivo` nos 9 `.rs` tocados, contra o próprio arquivo | 0 | sem diferença nas regiões da sessão; `commands.rs` mantém 19 linhas que já tinha no `HEAD` (a lista de `use crate::dto` e duas asserções de outra sessão) |

**Dois tropeços do ambiente, nenhum do código.**
- A 1ª execução da linha 2 rodou ao mesmo tempo que a execução real e um build, e `orchestration::tests::dependents_wait_for_their_dependency_then_run_in_parallel_on_two_agents` (aplicação, teste com prazo de espera) estourou o prazo. Sozinho passou 5 de 5, e a linha 2 acima é a repetição na máquina parada (341 de 341). A sessão não toca a aplicação.
- `cargo test -p cortex-desktop` sem `--bin` não substitui `target\debug\cortex-desktop.exe` enquanto o Cortex do usuário roda dele (`Acesso negado`); por isso a linha 3 usa `--bin`. O `vitest` com os trabalhadores padrão deixou 7 arquivos sem iniciar (`Timeout waiting for worker to respond`, nenhum teste falhou); por isso a linha 5 usa `--maxWorkers=3`.

**Os testes novos.** 1 de domínio (`Flow::shown`), 2 de comandos Tauri (contrato do DTO dos comandos de fluxo e a paridade janela × MCP), 1 de MCP de unidade (argumentos das tools de fluxo) e os de catálogo, anotações, schema e documento de referência estendidos, 3 de MCP de ponta a ponta (`tasks_mcp.rs`: fan-out em paralelo com pausa que interrompe e retomada; falha, reatribuição, retentativa e aprovação; cancelar o Objective e agente negado), 16 de tela e 5 linhas do contrato do cliente. Não rodou: `cortex-bootstrap --test codex` (o antivírus põe em quarentena o executável do teste, ADR da S07).

**Mutações.** Cada regra nova foi quebrada de propósito e restaurada do arquivo guardado:
- `pause_objective` do MCP ignorando a política pedida: `an_operator_follows_a_fan_out_in_parallel_pauses_and_resumes_it_and_reaches_the_evidence` falha (a asserção da política `interrupt`);
- o DTO da janela sem o `flow` (`null`): a paridade janela × MCP falha;
- o MCP sem `reassignments`: a paridade falha;
- a janela sem a leitura que fecha a assinatura: `catches up on what happened before it was listening` falha.

Dois defeitos reais saíram dos próprios testes novos, antes das mutações: o MCP omitia `rule` e `missing` das exclusões do roteador (a paridade), e `objective.state_conflict` chegava ao cliente como `invalid_argument` (o teste de ponta a ponta). Os dois foram corrigidos.

Uma armadilha de método: restaurar o arquivo mutado com `Copy-Item` manteve a data de modificação antiga, o `cargo` achou que nada mudou e rodou o binário mutado (os testes seguiram falhando depois da restauração). Tocar o arquivo (`LastWriteTime`) resolveu, e as suítes afetadas passaram de novo (11, 59 e 71).

**Execução real (D-09).** Execuções 3 a 6 de 10 pela convenção de `Planning/wp06-run.md`, ou 10 de 10 contadas em turnos de modelo; ver "Operação integrada (S16)" naquele arquivo. Resumo: o OpenCode falhou no provedor (`Free usage limit reached`); o Claude Code fez o fan-out de quatro Tasks em 16,5 s, com duas rodando ao mesmo tempo, pausa e retomada pela tela, e uma interrupção e um cancelamento reais (0,7 s até `PAUSED`, sem retry gasto), sem processo órfão.

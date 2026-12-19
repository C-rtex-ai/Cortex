# Cortex — TODO (trabalho atual)

> Operacional. Tese, invariantes, estágios e decisões estão em `Plan.md`. Aqui ficam os pacotes de trabalho, a ordem recomendada, o critério de conclusão de cada um e os bloqueios.
> Escolha o pacote de maior valor pelo estado real do repositório, não pela ordem deste arquivo.

## Como usar

1. Antes de editar: `git status --short`. Identifique alterações não relacionadas e preserve-as.
2. Leia o pacote escolhido, as invariantes citadas (Plan §3) e os módulos alvo. Não leia o Plan nem este arquivo inteiros para uma tarefa.
3. Confirme no código qualquer afirmação daqui antes de agir sobre ela.
4. Teste focado primeiro; suíte ampla no fim. Não reexecute suíte cara sem mudança.
5. Marque um pacote como concluído só com evidência registrada na própria entrada (comando, resultado, data).
6. Ao encontrar problema real, aplique Plan §11. "Pertence a outro estágio" não é motivo para deixá-lo.
7. Antes de encerrar: `git diff --check`, revisão do diff, lista de arquivos alterados e registro do que não foi verificado.
8. Ao encerrar, deixe uma linha para o próximo pacote: `Config: Model: [modelo] | Effort: [esforço] | Reason: [motivo]`.

## Snapshot (2026-10-18, histórico — WP-04 e WP-05 concluídos depois; ver Planning/baseline.md)

- Linha de base registrada no QA de 2026-10-17 (não reexecutada): Rust 790 passando, UI 409 passando, 0 falhas.
- `Planning/` sem alterações não commitadas. Há alterações em landing, commercial, skills e documentos de produção (D-07).
- Linha de base 2026-10-18 (WP-01): Rust 931 passando, 8 ignorados, 0 falhas; clippy limpo.
- Linha de base 2026-10-18 (WP-02): `cargo test --workspace --exclude cortex-desktop --no-fail-fast` 932 passando, 8 ignorados, 0 falhas (33 suítes); `cargo test -p cortex-desktop` 49 + 1 (binário real) passando; clippy limpo. Uma execução anterior do workspace falhou em `idle::tests::an_agent_busy_with_a_task_is_not_released` (ver candidatos de WP-02).
- Linha de base 2026-10-19 (WP-03, com os defeitos achados corrigidos): `cargo test --workspace --exclude cortex-desktop --no-fail-fast` 952 passando, 8 ignorados, 0 falhas (33 suítes); `cargo test -p cortex-desktop` 49 + 1; clippy limpo.
- Próximo pacote recomendado na época: **WP-04** (D-07 aprovada em 2026-10-19). WP-04 e WP-05 foram concluídos em 2026-10-19 (Planning/baseline.md).

## Decisões tomadas (2026-10-19)

Decisões completas em Plan §6. Pendentes e sem bloqueio de pacote: D-01 (Claude Code como referência) e D-04 (remoção de agente na UI). Ainda aguardam confirmação.

| # | Decisão | Pacotes desbloqueados | Efeito no trabalho |
| --- | --- | --- | --- |
| D-02 | Aprovada: conclusão de Task exige verificação por evidência | WP-07, WP-08 | Desenho em ADR antes de implementar |
| D-06 | Aprovada: pipeline autônomo suspenso | Execução autônoma liberada só após revisão | Suspensão feita no WP-04 |
| D-07 | Aprovada: commitar `Planning/` e o `.gitignore` (`.cortex/`, `target/`). Landing, vídeo, skills e documentos de produção ficam fora deste ciclo | WP-04, WP-05 | Commits no WP-04. Os outros grupos não são tocados |
| D-09 | Aprovada: execuções reais de até 10 tarefas simples, com Claude Code e OpenCode alternados. Teto por execução | WP-06, WP-08 | Não é Stage D: não valida o segundo runtime |

## Pacotes de trabalho

Cada pacote traz: objetivo, motivo, escopo (dentro e fora), aceite, validação, dependências e configuração.

### WP-01 — Recuperação verificada com processos reais (concluído em 2026-10-18)

- **Objetivo:** após término abrupto do Cortex com agentes em `READY` ou `BUSY`, o reinício deixa o estado consistente e nenhum processo órfão.
- **Motivo:** a recuperação de boot existe e tem testes unitários (`cortex-application/src/recovery.rs`), mas a validação real cobriu só o encerramento gracioso. É a garantia de confiabilidade que o produto promete.
- **Escopo:** harness que mata o processo do Cortex em pontos definidos, e em um caso também a árvore do runtime. Verificar a reconciliação do Plan §4.3 para Agent, Task e Process. Corrigir divergências encontradas.
  **Fora:** reanexar sessões; retomar saída de agente; novos estados; mudanças de UI.
- **Aceite:**
  - 20 de 20 execuções terminam com estado consistente (I9, I10) e zero processos órfãos.
  - Cada execução registra o ponto de falha, o estado antes e depois, e os processos encontrados.
  - Teste de regressão para cada divergência corrigida.
- **Validação:** testes focados de `cortex-application` (recovery) e `cortex-infrastructure` (processos); harness; roteiro de regressão (Plan §7) no app real ao final.
- **Pré-condição:** `git status` sem alterações não commitadas em `crates/`.
- **Dependências:** nenhuma.
- **Config:** **Model:** Opus 5.5 (`opus`) · **Effort:** high · **Reason:** falhas cruzadas de processo, identidade de PID e reconciliação de estado exigem análise de causa raiz. Correções isoladas podem seguir para Sonnet high.
- **Evidência (2026-10-18):**
  - Harness `crates/cortex-bootstrap/tests/kill_recovery.rs`: o binário de teste se reexecuta como o Cortex, é morto com `TerminateProcess` e o teste sobe um Core no mesmo diretório de dados. Runtime stub (`cmd.exe` + `ping.exe`): custo zero de tokens. Cada tentativa grava `target/tmp/kill-recovery/<rótulo>/trial.json` (ponto de morte; Agent, Task, Execution e registros de processo antes e depois; processos vivos encontrados por PID e criação) e `<cenário>.json`.
  - **20 de 20** nos pontos definidos (10 pontos × 2; `cargo test -p cortex-bootstrap --test kill_recovery`): ocioso, `STARTING`, `READY`, dois `READY`, `READY` com árvore de descendentes, `BUSY` com Task `RUNNING`, `BUSY` + `READY`, `STOPPING`, `READY` em pseudoconsole (ConPTY) e `READY` com a árvore do runtime já encerrada de fora e o Core sem saber (agente `READY` sem registro). Cada ponto confere o que ficou em disco antes de valer (estados, registros, Tasks `RUNNING`, processos). Em todas: agente ativo → `CRASHED(recovery.cortex_restart)`, Task `RUNNING` → `READY` com a tentativa `CRASHED`, nenhuma tentativa duplicada, zero registros e zero processos vivos (por PID e criação), segundo boot sem mudança. Seis rodadas completas do código final (histórico em `target/tmp/kill-recovery/history.jsonl`): 120 mortes nos pontos definidos, 0 violações.
  - Além dos 20, nas mesmas seis rodadas: 48 mortes em momentos de um laço de start/stop, 30 no mesmo laço sobre ConPTY, 30 com um Cortex que cria processos suspensos sem pausa (2781 criados), todas com 0 violações e 0 processos vivos; um sobrevivente real plantado por rodada (encerrado com a árvore por identidade, `orphans_terminated = 1`) e um PID reutilizado (processo intocado, registro descartado).
  - Roteiro do Plan §7 no app real (Tauri + Claude Code real em terminal, nenhum prompt enviado): criar → `READY` → saída vista → parar → zero processos; e morte abrupta do app com `READY` seguida de reinício. 22 de 22 verificações (script fora do repositório).
  - `cargo clippy --workspace --all-targets -- -D warnings`: limpo. `cargo test --workspace --exclude cortex-desktop`: 931 passando, 0 falhas, 8 ignorados (33 suítes). `cargo fmt` limpo nos crates tocados.
  - Uma revisão independente (dois agentes, só leitura) apontou fraquezas do harness e do ADR; as confirmadas foram corrigidas: `tree_killed_too` não chegava de forma estável ao seu ponto (agora chega, e todo ponto tem pré-condição), a morte ao vivo não era assertada (agora é), tabela de processos vazia lia como "nada vivo" (agora falha), `taskkill` por PID (agora por PID e criação no mesmo script), hosts órfãos em caso de pânico (agora há guarda), histórico sem retenção, laço sem exposição medida, cobertura do ConPTY.
- **Divergências encontradas (gravidade estimada):**
  1. P2, corrigida. Um processo criado suspenso e ainda sem job próprio sobrevivia à morte do Cortex dentro do `CreateProcess`, sem registro (suspenso, fora de qualquer job): 4 de 16 mortes de laço antes da correção (duas rodadas, anteriores ao histórico retido); 0 de 108 mortes de laço e tempestade depois (histórico). Correção: o Cortex entra em um Job Object com kill-on-close (ADR 0019). Regressão: `a_contained_cortex_takes_a_child_still_suspended_with_it`, `suspended_children_being_created_when_the_cortex_is_killed_die_with_it` e os controles `without_the_containment_...`, que mostram o vazamento sem a contenção. Mudança de comportamento a revisar: os auxiliares do WebView2 agora morrem junto com o Cortex, inclusive na saída normal.
  2. P3, corrigida. A gravação parcial `.arquivo.<uuid>.tmp` deixada por uma morte no meio da escrita nunca era removida. Correção: `remove_partial_writes` no boot, que não toca nos temporários de `workspaces.json` (diretório padrão, que outra instância pode usar). Regressão: `partial_writes_are_removed_and_nothing_else_is_touched`, `a_partial_write_left_by_a_killed_cortex_is_removed_at_boot`, `the_temporary_file_of_the_workspace_history_is_left_alone` e `a_partial_write_that_cannot_be_removed_never_stops_the_boot`.
- **Observações:**
  - O Job Object por árvore já encerrava toda árvore registrada quando o Cortex morre. Por isso nenhuma morte real deixou sobrevivente registrado, e o caminho "encerrar sobrevivente por identidade" só é alcançável plantando um (variantes `Survivor` e `ReusedPid`).
  - O "marcador de owner" do Plan §4.3 e do I8 é o registro de `processes.json` (PID + criação + executável), como no ADR 0005. Nenhuma ação sobre processo usa o nome.
  - O Plan §4.3 prevê `BLOCKED` para retry potencialmente destrutivo; o código aplica a política de retry (`READY` ou `FAILED`), porque `BLOCKED` ainda não existe como estado de Task (§4.2).
- **Não verificado:** morte durante o próprio recovery (cada passo é idempotente, por leitura do código); runtimes Codex e OpenCode com processos reais; o caminho `SystemCommands` (sondas de saúde) tem a mesma janela e a mesma correção, mas nenhuma morte do harness o atinge; aninhamento do job dentro de um job que proíbe aninhar e profundidade máxima; compilação fora do Windows; os avisos `process.containment_unavailable` e `storage.partial_write_scan_failed` não têm teste (só o `partial_write_not_removed` tem). A segunda comparação de boot é grossa (estado projetado, sem carimbos de tempo). `cargo fmt --all -- --check` falha em `crates/cortex-application/src/runtimes.rs`, divergência anterior que não foi tocada.

### WP-02 — Fechamento com processo ativo (F-02) (concluído em 2026-10-18)

- **Objetivo:** fechar a janela nunca deixa o processo do Cortex vivo sem janela.
- **Motivo:** defeito P2 aberto (QA 2026-10-17). A causa pode ser comum com WP-01.
- **Escopo:** identificar a causa (logs de `core.draining` e `core.stopped`, handle da janela, thread da UI); corrigir; teste de regressão.
  **Fora:** mudanças de design da janela.
- **Aceite:** 10 de 10 fechamentos nativos, com e sem agente `READY`, terminam em até 5 s, com sequência de drain completa nos logs e zero órfãos.
- **Validação:** teste focado e 10 execuções no app real (fechamento por WM_CLOSE).
- **Dependências:** começar pela investigação; se a causa for a mesma de WP-01, fechar os dois juntos.
- **Config:** **Model:** Sonnet 5.5 (`sonnet`) · **Effort:** high · **Reason:** causa desconhecida, mas em código de ciclo de vida com escopo definido.
- **Causa (2026-10-18):** não era o `shutdown`, e sim a janela que nunca existiu. Quando o WebView2 não cria a janela, o `tauri-runtime-wry` só chama `log::error!` (`Message::CreateWindow` em `handle_user_message`) e o Cortex não instala logger. O `setup` do Tauri volta `Ok`, o laço do tao roda sem janela e nada pede a saída: `ExitRequested` e `Exit` nunca acontecem, então `core.draining` nunca é registrado. O processo fica vivo com o Core, a porta MCP e o lock da instância; o log termina em `mcp.started`; `CloseMainWindow` não tem janela a fechar. O ADR 0001 já registrava o estado ("o Tauri segue rodando sem janela") e o deixava para uma UI de startup que não veio. Segundo modo, mesma família: o controller do WebView2 nunca completa e a thread principal fica dentro do `Ready` (`create_controller → wait_with_pump`); o tao enfileira WM_CLOSE e o pedido de saída enquanto o handler não volta (`should_buffer`), então nada de dentro do processo sai dali.
- **Evidência da causa** (app real, depurador `cdb` não invasivo e com pontos de parada; scripts e resultados em `target/tmp/wp02-close-trials/`, fora do Git):
  - Instância com WebView2 inválido (`WEBVIEW2_BROWSER_EXECUTABLE_FOLDER` inexistente): após 20 s, viva, sem janela do Tauri (só `Tao Thread Event Target` e IME), thread principal em `tao::...::run_return → GetMessageW`, MCP preso, log até `mcp.started`; `CloseMainWindow` devolve `true` e nada acontece. Depurador: nenhuma exceção `e06d7363` (sem panic) e `WebView2: Failed to find the WebView2 client dll`.
  - Gatilho realista, sem pasta falsa: uma segunda instância com o mesmo perfil WebView2 e outros argumentos (por exemplo, uma com `--remote-debugging-port` e outra sem) cai no mesmo estado. É o cenário do QA, que rodava instâncias com e sem CDP.
  - Segundo modo (`WEBVIEW2_USER_DATA_FOLDER` sob um arquivo): thread principal em `Ready → WebviewWindowBuilder::build → create_controller → wait_with_pump`; com ponto de parada em `on_close_requested`, o WM_CLOSE nunca chega lá.
  - Hipóteses refutadas: um panic guardado pelo tao e relançado na próxima mensagem (um `WM_NULL` não destravou, e não há exceção); travamento em `release_events`/`Subscription` (o barramento não segura lock durante a entrega) ou no `shutdown` (nunca foi chamado).
- **Correção:** `apps/desktop/src-tauri/src/main.rs` — o hook `setup` pergunta ao runtime se a janela existe (`window_is_open`: `get_webview_window` + `is_visible`, que só responde para janela criada); se não existe, `RunningCore::record_window_unavailable` registra `window.unavailable` e o app sai pelo caminho normal (`exit(1)` → `Exit` → drain), com código de saída de falha. Para o segundo modo, `guard_window_opening` (60 s, `WINDOW_OPEN_TIMEOUT`): se o `setup` não rodou nesse prazo, outra thread registra, faz o drain do Core e encerra o processo com código 1. O guarda só é armado com o runtime do WebView2 instalado (`tauri::webview_version()`): sem ele, o build de release mostra o diálogo do próprio Tauri (com o link de download) de dentro dessa mesma chamada, e o guarda o fecharia enquanto o usuário lê; depois do diálogo, o hook cuida da saída. ADR 0001 atualizado.
- **Antes e depois (build `target/e2e`):** WebView2 inválido, antes: vivo após 20 s, sem drain; depois: saiu em 1,35 s, com `window.unavailable`, `core.draining`, `core.stopped`, `mcp.stopped`. Conflito de perfil, antes: vivo, `CloseMainWindow` sem efeito; depois: saiu em 255 ms. Perfil que trava, antes: vivo após 20 s; depois: saiu em 60,4 s, mesma sequência.
- **Testes:** `tests/window_failure.rs` (binário real com pasta de navegador inexistente: sai em até 20 s com falha, `window.unavailable` antes de `core.draining` antes de `core.stopped`); com a verificação do `setup` desligada, o teste falha depois de 20 s ("the app has no window and stays alive"). O teste vale só em build de debug (em release, sem runtime, o diálogo do Tauri espera o usuário). Em `main.rs`: `window_is_open` com o runtime mock (sem janela / com janela; o mock responde por toda janela que tem, então o caso "registrada no Tauri e ausente do runtime" é só do teste do binário) e o guarda (dispara, não dispara com a janela aberta, não dispara se o hook cai). Em `cortex-bootstrap/tests/lifecycle.rs`: `window.unavailable` registrado como erro antes do drain. O caminho do guarda de ponta a ponta (travamento, drain por outra thread, saída) foi verificado à mão, não por teste automático: o prazo é constante e o gatilho (perfil inválido) depende do comportamento do WebView2.
- **Aceite (2026-10-18, build final):** 10 de 10 fechamentos nativos (`CloseMainWindow`, WM_CLOSE) saíram em até 2,5 s (limite: 5 s): 5 sem agente (53 a 2471 ms; três com a porta de depuração do WebView2 ligada) e 5 com agente `claude-code` em `READY` (648 a 1282 ms). Em todas: `core.draining`, `core.stopped`, `mcp.stopped`; zero processos órfãos (PID e criação dos descendentes antes do fechamento, conferidos depois, incluindo o `claude.exe` e o WebView2); porta MCP livre. Mais 20 fechamentos sem agente (0 a 2,5 s depois da janela, com e sem porta de depuração) no build anterior à última revisão: 20 de 20, até 2386 ms. Antes da correção, 29 de 29 fechamentos de instâncias saudáveis (24 sem agente, de 0 a 5 s depois de a janela aparecer, 5 com agente) também saíram: o fechamento de uma janela que existe nunca foi o defeito. Registros por tentativa (PID, início, fechamento, saída, eventos, órfãos) em `target/tmp/wp02-close-trials/results.jsonl`.
- **Verificação:** `cargo clippy --workspace --all-targets -- -D warnings` limpo; `cargo test --workspace --exclude cortex-desktop --no-fail-fast` 932 passando, 8 ignorados, 0 falhas; `cargo test -p cortex-desktop` 49 + 1 passando; `cargo fmt -p cortex-desktop -p cortex-bootstrap -- --check` limpo.
- **Limites do que foi provado:** o estado capturado no QA (PID 10580) não foi guardado. A causa explica todas as observações exceto uma: o QA leu `MainWindowHandle` = 0, e as instâncias reproduzidas mostram o handle do `Tao Thread Event Target` (não zero). Pode ser um valor em cache lido antes de a janela existir, mas não foi demonstrado. O gatilho do QA é inferido do que ele descreve (instâncias com e sem CDP em sequência), não observado.
- **Revisão independente** (um agente, só leitura): sem defeito no mecanismo principal; apontou dois problemas do guarda, corrigidos (diálogo de runtime ausente do Tauri morto pelo prazo; prazo de 30 s curto para início frio, agora 60 s e armado só com runtime) e lacunas de teste, registradas acima.
- **Não verificado:** o prazo de 60 s em máquina lenta ou com o runtime do WebView2 atualizando; o diálogo de runtime ausente em build de release (lido no código do `tauri-runtime-wry`, não executado); runtime do WebView2 ausente de verdade (usei pasta inexistente e perfil inválido); logoff real; Windows sem desktop interativo; build de release.
- **Defeitos e candidatos encontrados:**
  1. P3. O Cortex fecha sozinho, sem mensagem na tela, quando a janela não abre; o rastro é `window.unavailable` no log e o stderr (invisível no build de release). Mensagem nativa ou tela de diagnóstico é decisão de UI (fora de WP-02). Sem logger instalado, todo `log::error!` do Tauri/wry/tao se perde; instalar uma ponte para o log do Core é pequeno e vale um candidato.
  2. P3. `idle::tests::an_agent_busy_with_a_task_is_not_released` (`crates/cortex-application/src/idle/tests.rs:207`) falhou uma vez em três execuções do workspace (`Ready` em vez de `Running`) e 0 em 80 isoladas. O teste espera o Agent `Busy` e lê a Task logo depois, sem espera: ou é corrida do teste, ou a janela entre o Agent `Busy` e a Task `Running` é observável (I2, I5). Não investigado.
  3. P4. O roteiro de fechamento real (`trials.ps1`, `agent-setup.mjs`, os scripts de captura de stacks) vive em `target/tmp/wp02-close-trials/`; não está versionado. Candidato a roteiro do Plan §7 se o fechamento voltar a falhar.
  4. P4. `cargo fmt --all -- --check` falha em sete arquivos que este pacote não tocou (`cortex-application`: `runtimes.rs`, `setup.rs`; `cortex-runtime-claude-code`: `lib.rs`; `cortex-runtime-codex`: `lib.rs`, `tests.rs`; `cortex-runtime-opencode`: `lib.rs`, `tests.rs`). Entra em WP-05.
  5. P3, 2026-10-22. O fechamento da janela deixou o app vivo sem janela em 5 de 7 instâncias durante cerca de 10 minutos, sem relação com a sessão 05 e sem reprodução depois (74 fechamentos, `Planning/wp06-run.md`, "Investigação do fechamento"). Contenção: o log da cadeia (`window.close_requested`, `window.destroyed`, `window.exit_requested`) e um guarda de 10 s depois do pedido de fechamento (`window.close_stalled`, drain, saída 1), no molde de `guard_window_opening`. A causa do `Destroyed` ausente segue desconhecida.

### WP-03 — Auditoria de panics e `unsafe` nos caminhos de processo (concluído em 2026-10-18)

- **Objetivo:** nenhum `unwrap` ou `expect` no caminho operacional pode derrubar o Core, e cada `unsafe` declara seu invariante.
- **Motivo:** ~670 ocorrências fora de testes (contagem heurística) e ~52 blocos `unsafe` em código que controla processos.
- **Escopo:** `cortex-infrastructure` (`processes`, `pty`, `orphans`, `locator`, `filesystem`, `storage`), `cortex-application/src/recovery.rs` e `cortex-bootstrap`. Converter em erro estruturado (`{code, category, message, cause?, remediation?, correlation_id}`) ou justificar. Comentário de invariante em cada `unsafe`.
  **Fora:** o restante do código; refatoração sem defeito.
- **Aceite:** inventário com contagem antes e depois por arquivo; zero `unwrap`/`expect` sem justificativa nos módulos listados; cada `unsafe` com invariante; teste para cada caminho de erro convertido; nenhum `#[allow]` novo.
- **Validação:** `cargo clippy --workspace --all-targets -- -D warnings`; testes focados.
- **Dependências:** WP-01 (mesmos arquivos; em sequência).
- **Config:** **Model:** Sonnet 5.5 · **Effort:** high · **Reason:** revisar `unsafe` e caminhos de erro exige cuidado, mas o escopo é bem delimitado.
- **Medição (2026-10-18):** `unwrap`, `expect` e `unsafe` contados por um lexer de Rust (comentários, strings, strings cruas, caracteres, lifetimes) que parte de `lib.rs`/`main.rs`, segue os `mod x;` e descarta todo item sob `#[cfg(test)]` ou `#[test]`, inclusive módulos de teste em arquivo próprio; `tests/` nunca é visitado. Segunda medição, feita pelo compilador: `cargo clippy --workspace --exclude cortex-desktop --lib --bins -- -W clippy::unwrap_used -W clippy::expect_used -W clippy::undocumented_unsafe_blocks -W clippy::missing_safety_doc` deu 22 `expect`, 0 `unwrap` e 0 `unsafe` sem `// SAFETY:`. Os 22 coincidem com o lexer, que vê a mais o módulo `cortex_domain::testing` (só compila com a feature `testing`, usada por dev-dependencies: código de teste).
- **A contagem do Motivo estava errada nos `unwrap`/`expect`:** os ~670 eram o texto anterior ao primeiro `#[cfg(test)]` de cada arquivo (hoje 715), e 696 deles estão em 14 arquivos de teste ou de apoio a teste sem `#[cfg(test)]` próprio (`tests.rs`, `testing.rs`, `fixture.rs`, `test_support.rs`). Os ~52 `unsafe` estavam certos: 44 em produção e 9 em `tests/processes.rs`, todos com `// SAFETY:`.
- **Inventário (antes → depois).** As chamadas não mudaram; mudaram comentários, um defeito pequeno e os testes.

  | Arquivo | `unwrap` | `expect` | `unsafe` | `unreachable!`/`assert!` |
  | --- | --- | --- | --- | --- |
  | `cortex-infrastructure/src/processes.rs` | 0 → 0 | 1 → 1 | 14 → 14 | 6 → 6 (stubs não-Windows) |
  | `cortex-infrastructure/src/pty.rs` | 0 → 0 | 2 → 2 | 15 → 15 | 8 → 9 (stubs; 1 `assert!` novo, em tempo de compilação) |
  | `cortex-infrastructure/src/orphans.rs` | 0 → 0 | 0 → 0 | 11 → 11 | 0 → 0 |
  | `cortex-infrastructure/src/locator.rs` | 0 → 0 | 0 → 0 | 4 → 4 | 0 → 0 |
  | `cortex-infrastructure/src/filesystem.rs`, `storage.rs` | 0 → 0 | 0 → 0 | 0 → 0 | 0 → 0 |
  | `cortex-application/src/recovery.rs` | 0 → 0 | 0 → 0 | 0 → 0 | 0 → 0 |
  | `cortex-bootstrap/src/lib.rs` | 0 → 0 | 0 → 0 | 0 → 0 | 0 → 0 |
  | **Escopo** | **0** | **3** | **44** | 14 → 15 |

  Fora do escopo, sem alteração: 19 `expect` (`cortex-domain` 10, `cortex-application` 5, `cortex-runtime-*` 3, `cortex-infrastructure/src/skills.rs` 1) e 0 `unwrap`; `cortex-mcp` e `cortex-desktop` zerados. Não triados um a um.
- **Triagem.** (a) Alcançáveis por saída de runtime, arquivo, SO ou entrada externa: **nenhum**; nada foi convertido, e por isso não há teste de caminho de erro novo. (b) Três invariantes mantidos, cada um com comentário `INVARIANT` e aplicação: `advance` em `processes.rs` (os três pontos de chamada só fazem transições que `ProcessState::transition_to` aceita; teste `the_transitions_the_manager_makes_are_valid`) e as duas conversões de `coord` em `pty.rs` (`TerminalSize` tem campos privados e só `parse`, 20–400 × 5–200, e `Default`, 80×24, a constroem; `const _: () = assert!(MAX_COLS/MAX_ROWS <= i16::MAX)` quebra o build se o limite crescer; teste `the_console_takes_every_size_a_terminal_can_have`). Também documentados: os 14 `unreachable!` dos stubs não-Windows (`Job::new` e `Console::create` sempre falham e são o único construtor), os índices e fatias que o clippy aponta (`image_path`, leitores de linha, `payload["exit_code"]`, `command_line`) e as somas `Instant + Duration` (todas com constantes). (c) O resto é código de teste.
- **Alterações, primeira rodada (2026-10-18):** `crates/cortex-infrastructure/src/{pty,processes,orphans}.rs`; neste `Planning/`, `Plan.md` (estado atual, duas linhas) e este arquivo. 13 comentários `SAFETY` reforçados (os que diziam "plain call" ou "as above" agora dizem o que vale); dois comentários de `orphans.rs` que afirmavam o que o código não garante foram corrigidos; `TerminateProcess` e `CloseHandle` com resultado ignorado dizem por quê. Defeito pequeno corrigido (Plan §11.3): `close_stdin` lia mutex envenenado como contenção (`try_lock().ok()`); agora usa um `try_lock` que recupera o envenenado, como `lock` (teste `try_lock_takes_a_free_or_poisoned_lock_and_leaves_a_held_one`). Nenhum `#[allow]` novo.
- **Revisão independente, primeira rodada** (dois agentes, só leitura; um deles com Opus): confirmou a triagem (`advance`, `coord`, índices, durações constantes) e que os 44 blocos `unsafe` são sólidos em memória e em posse de handles. Achou os sete pontos abaixo.
- **Defeitos encontrados e corrigidos (2026-10-19, a pedido):**
  1. P3, corrigido. `end_survivor` podia encerrar um processo alheio: o PID de um filho vem de uma listagem e só era aberto depois. Agora uma segunda listagem, tirada com o handle aberto (o PID não muda de dono enquanto há handle), tem de nomear o mesmo pai, além de `created >= parent_created` (`is_child_of`). Sem `NtQueryInformationProcess` e sem feature nova do `windows-sys`. Testes: `a_child_is_only_one_that_began_after_its_parent_and_is_still_named_by_the_os` e `a_process_listed_as_a_child_that_another_program_now_owns_is_never_ended` (um processo real listado como filho da raiz sobrevive; com a checagem removida o teste falha). Limite, documentado em `discover`: um intermediário que sai entre as duas listagens não é rastreado, e o que ele iniciou não é achado.
  2. P3, corrigido no que dá. A árvore inteira é achada com a raiz viva, então falhar ao achá-la deixa a raiz e o registro para o próximo boot (teste `a_whole_tree_ends_and_a_listing_that_fails_first_leaves_the_root_alive`). Descendentes e raiz são mandados encerrar juntos, sem esperar entre eles, e a espera vem depois; a varredura final roda ao menos uma vez. Limite que ficou: depois que a raiz morre, um erro (descendente que não encerra, varredura que falha) mantém um registro que o boot seguinte descarta como `Gone`, porque o registro só nomeia a raiz; o erro fica no log uma vez. O comentário de `reconcile_orphans` agora diz isso. Guardar os sobreviventes pediria registros novos de processo: não foi feito.
  3. P3, corrigido. Descendente que o SO só deixa ler vira membro não encerrável e é reportado (`end_survivor` falha), sem ser tocado (teste `a_descendant_the_os_lets_cortex_read_but_not_end_is_reported_not_skipped`). O que o SO nem deixa ler, ou que falha ao abrir por outro motivo, não está provado como da árvore e é ignorado, para um processo de sistema com PPID coincidente não travar a recuperação em todo boot. `TerminateProcess` é assíncrono: cada membro é esperado, e a varredura final acha o que a árvore iniciou nesse meio-tempo.
  4. P3, corrigido. `Observer` envolve `on_output`, `on_terminal_output` e `on_exit` em `catch_unwind`: o leitor continua drenando e a saída é registrada mesmo se `on_exit` panica. Um registro por callback e processo (`process.observer_panicked`), e só mensagem literal vai ao log (uma montada com `format!` pode carregar saída do agente, I19). Testes `an_observer_that_panics_neither_stops_the_reading_nor_hides_the_exit` e `a_terminal_observer_that_panics_keeps_receiving_the_output_and_the_exit`, que falham sem o guarda. Contrato anotado em `ProcessObserver`.
  5. P4, corrigido. `ids.rs` usa um `ContextV7` compartilhado com timestamp explícito: um relógio anterior a 1970 vira a época (IDs únicos; só a ordem por tempo se perde, e a ordem dentro do processo continua, com teste). `filesystem::temp_path_for` usa `Uuid::new_v4()`. Decisão: a `IdPort` continua infalível e não há erro de boot para relógio inválido.
  6. P4, corrigido. Os 7 pontos de `thread::spawn` de produção usam `Builder::spawn` (hoje zero, pelo lexer). `threads.rs` (novo): `Spawn`, `os_thread`, `on_a_thread_or_here`. `stop_running_agents` roda o stop na própria thread do desligamento e registra `runtime.stop_thread_not_started`; `RuntimeHealthBoard::refresh` grava `runtime.health_check_not_started`, solta `in_flight` e deixa a próxima listagem reverificar; `RuntimeSetupBoard::check` mostra o runtime como indisponível, com o motivo, em vez de "verificando" para sempre; `install` falha com `setup.thread_not_started`, marca as tarefas `Failed` e libera o job (a thread extra que esperava o job foi removida: o refresh de saúde virou o `after` do job); `commands.rs` falha com `setup.output_not_read` e encerra a árvore. Cada recusa tem teste, com o `Spawn` trocável no board.
  7. P4, corrigido. `Handle<'a>` é `BorrowedHandle<'a>` no Windows (e `PhantomData` fora dele) em `Job::assign_handle`, `identity_of_handle` e `pty::Process::handle`; `assign_current_process` usa `BorrowedHandle::borrow_raw` do pseudo handle, com `SAFETY`. Os blocos `cfg(not(windows))` foram conferidos num crate de teste fora do repositório.
- **Alterações, segunda rodada (2026-10-19):** `cortex-infrastructure` (`orphans`, `processes`, `pty`, `commands`, `ids`, `filesystem`, `tests/processes.rs`), `cortex-application` (`threads` novo, `lib`, `runtime`, `runtimes`, `setup` e seus testes) e uma frase de contrato em `cortex-domain/src/ports.rs`. Nenhum `#[allow]` novo; `unsafe` em produção continua 44 blocos.
- **Revisão independente, segunda rodada** (Opus no reparo de `end_survivor`, Sonnet nas threads e nos IDs): sem defeito na troca de `PID` (a segunda listagem prende o processo aberto), nos handles, nos laços, no prazo nem na conta de `uuid`; o `ContextV7` compartilhado mantém a ordem de `now_v7`. Achados corrigidos: encerrar descendentes e esperar um a um com prazo único deixava a raiz reiniciar filhos e pulava a varredura (agora todos são avisados antes de qualquer espera); a mensagem de panic do observer podia carregar saída do agente (agora só literal, uma vez por callback); erro inesperado ao abrir um candidato não provado travaria a recuperação (agora é ignorado); o teste do descendente só legível não passava por `discover` (agora passa, com o abridor trocável); um texto de remediação perdeu a barra de continuação; o runtime recusado ficava "indisponível" por 60 s sem nova verificação; a verificação recusada ficava "verificando" para sempre; o stop em linha podia desenrolar um panic no desligamento (agora é contido). Registrados como limite: intermediário que sai entre as duas listagens, registro pós-morte da raiz, e stops em linha serializados fora do prazo (anotado em `stop_running_agents`).
- **Verificação (2026-10-19, árvore final, comandos reexecutados depois da última alteração de código):** `cargo clippy --workspace --all-targets -- -D warnings` limpo. `cargo test -p cortex-infrastructure` 164 passando; `-p cortex-application` 227; `-p cortex-bootstrap` 106 passando e 8 ignorados (inclui as 19 mortes reais de `kill_recovery`, que passam com a varredura nova). `cargo test --workspace --exclude cortex-desktop --no-fail-fast` 952 passando, 8 ignorados, 0 falhas, 33 suítes (935 no fim da primeira rodada, 932 na linha de base de WP-02). `cargo test -p cortex-desktop` 49 + 1 passando. Medição pelo clippy repetida: 22 `expect`, 0 `unwrap`, 0 `undocumented_unsafe_blocks`. `cargo fmt -p cortex-infrastructure -- --check` limpo; em `cortex-application` só restam as diferenças que já existiam (`runtimes.rs`: `list_runtime_models` e seus testes; `setup.rs`: `models_unavailable`), que entram em WP-05.
- **Não verificado:** o código `cfg(not(windows))` só foi conferido por tipos (três blocos extraídos para um crate de teste), nunca executado. A troca de PID é simulada por uma listagem injetada, não vista acontecer; a recusa de thread, pelo `Spawn` trocável, não por esgotamento real do SO; o `ACCESS_DENIED` de um descendente real (processo de outro nível de integridade) não foi exercitado, só o caminho que recebe um handle somente leitura. Nenhuma execução no app real: as mortes do harness (`kill_recovery`) são o que exercita a recuperação com processos de verdade.

### WP-04 — Alinhar documentação e árvore com o código (concluído em 2026-10-19; ver Planning/baseline.md)

- **Objetivo:** README, guia do usuário e referência refletem o estado verificado.
- **Motivo:** divergências conhecidas: 14 contra 15 ferramentas MCP; painéis "inertes" que o commit `f6076cf` mudou; referências a "Sessão N" no README; a afirmação de que não há CI.
- **Escopo:**
  1. Commitar, por assunto, com autorização já dada (D-07): (a) `Planning/Plan.md` e `Planning/TODO.md`; (b) a exclusão de `.cortex/` e `target/` no `.gitignore`. Conferir com `git status` antes e depois.
  2. Suspender o pipeline autônomo (D-06): marcar `Planning/next-session.md` como suspenso no topo, e remover o bloco `hooks` de `.claude/settings.json` (o script `session_commit.py` fica no lugar). Não apagar arquivos.
  3. Alinhar `README.md`, `docs/user-guide.md`, `docs/reference.md`, `docs/development.md`. Confirmar no código cada painel e cada ferramenta MCP antes de editar. Substituir referências a sessões por referências ao Plan §5.
  **Fora:** reescrita da documentação; landing; vídeo; skills; documentos de produção. Esses grupos continuam não commitados e não são tocados.
- **Aceite:** cada afirmação alterada aponta para código ou teste; contagem de ferramentas MCP igual à do código; nenhum "Sessão N" como status em documentação de produto.
- **Validação:** conferência por busca; revisão do diff.
- **Dependências:** nenhuma. D-07 aprovada.
- **Config:** **Model:** Sonnet 5.5 · **Effort:** medium · **Reason:** edição documental com conferência mecânica contra o código.

### WP-05 — Linha de base reproduzível (concluído em 2026-10-19; resultados em Planning/baseline.md)

- **Objetivo:** um conjunto de comandos e um roteiro produzem o mesmo resultado em qualquer revisão.
- **Escopo:** `cargo fmt --all --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --workspace --exclude cortex-desktop`; `cargo test -p cortex-desktop`; em `apps/desktop/ui`, `npm run typecheck` e `npm test`. Registrar resultados, com data e commit, em documento de linha de base. Executar o roteiro de regressão do Plan §7 no app real.
  **Fora:** CI completo (decidir depois, ver candidatos).
- **Aceite:** resultados com data, commit e contagens; falhas pré-existentes listadas por arquivo; nenhum teste desabilitado para passar.
- **Dependências:** WP-04 concluído.
- **Config:** **Model:** Sonnet 5.5 · **Effort:** medium · **Reason:** execução de comandos e registro de resultados, sem decisão de projeto.

### WP-06 — Primeiro turno real com Claude Code

- **Objetivo:** uma Task executada por Claude Code do envio ao resultado, com registro completo.
- **Motivo:** o handshake até `READY` foi verificado, mas nenhum turno com modelo foi registrado. Sem essa linha de base, o Stage B não tem ponto de partida.
- **Escopo:** repositório de teste pequeno, fora deste repositório; uma tarefa simples e de baixo risco (por exemplo, escrever um teste que falta ou corrigir um erro com teste), executada com Claude Code (D-09). Registrar tempo, custo estimado, intervenções, resultado e logs.
  **Fora:** várias tarefas nesta etapa; tarefas complexas; Codex. OpenCode só na alternância aprovada (D-09).
- **Aceite:** execução completa com resultado registrado; custo e tempo anotados; zero processos órfãos ao final; falhas, se houver, classificadas.
- **Validação:** roteiro manual com artefatos (logs, diff, saída).
- **Dependências:** gasto autorizado (D-09). Recomendado depois de WP-01, pelo risco de processo órfão.
- **Config:** **Model:** Sonnet 5.5 · **Effort:** high · **Reason:** envolve processo real, saída estruturada e análise de falhas do runtime.
- **Resultado (2026-10-19, execução 1 de 10 de D-09; registro em `Planning/wp06-run.md`):** 19,4 s, custo não disponível, zero processos órfãos. Classificada como **falha de verificação**. Achado: Claude Code estruturado roda com `--permission-prompts none` e por isso nega `Edit` e `Bash`; o agente não alterou nada e o `npm test` seguiu falhando, mas a Task foi marcada `COMPLETED` porque o fim de turno é a conclusão. Não repetida. Também: a interface não permite cadastrar projeto (o sandbox foi adicionado a `projects.json` com o app fechado) e o Cortex não expõe custo nem tokens.

### WP-07 — Verificação de conclusão por evidência (D-02)

- **Objetivo:** uma Task só vira `COMPLETED` quando a verificação configurada passa, ou quando um humano aprova explicitamente. Caso contrário, fica em estado não concluído com motivo registrado.
- **Motivo:** hoje, o fim de turno com sucesso do agente é a conclusão. É a principal promessa de confiabilidade do produto ainda não implementada. O WP-06 confirmou: uma Task em que o agente não conseguiu escrever nada terminou `COMPLETED`.
- **Escopo, fase de desenho (ADR):** onde fica a configuração (por projeto: comando, código de saída esperado, timeout); o que acontece na falha (nova tentativa com a saída da verificação como contexto, ou `BLOCKED`); como a verificação roda (processo sob reserva e owner, I7 e I14); como a saída é redigida (I19).
  **Escopo, fase de implementação (após ADR aprovado):** transição e evento no domínio; aplicação; UI mínima; MCP. Testes de transição válida e inválida, de verificação que falha, e de cancelamento durante a verificação.
  **Fora:** verificação por LLM como juiz; fila de revisão humana; múltiplos comandos por tarefa.
- **Aceite:** ADR aprovado. Em projeto de teste, uma Task cuja verificação falha não vira `COMPLETED`; uma cuja verificação passa vira, com resultado registrado; cancelamento durante a verificação não deixa processo.
- **Validação:** testes focados de domínio e aplicação; uma execução real (repetição de WP-06) com verificação.
- **Dependências:** WP-01 (ciclo de processo confiável); WP-06 (linha de base real); D-02 aprovada.
- **Desenho (2026-10-19):** [ADR 0020](../docs/adr/0020-verificacao-por-evidencia.md), aceito com as decisões do usuário. A fase de implementação depende dele e segue as suas decisões: configuração em `config.json`, estado `BLOCKED` com aprovação humana pelo desktop e pelo MCP, verificação dentro da Execution e sob a Session, allow-list revisada e redação.
- **Estado (2026-10-21):** implementado em `7db5b94` (código), com testes em `48694fa`, `4976afc`, `6340c4e` e `2cab57b`. A sessão 04 da sprint acrescentou quatro testes (crash do Agent e ociosidade durante a verificação; `npm test` verde e vermelho) e corrigiu uma corrida de teste em `orphans.rs`. Execução no Windows registrada em `Planning/baseline.md` (seção "Execução do WP-07"). Pendentes: a validação no app e a execução real (repetição de WP-06, D-09).
- **Estado (2026-10-22, sessão 05 da sprint):** o ciclo de decisão está fechado no desktop e no MCP: a decisão humana grava a Execution que resolveu, é recusada se a Task avançou e é idempotente por `execution_id` (ADR 0020, "Fechamento do ciclo de decisão"); a tela de Tasks mostra a evidência de quem decide. A repetição real do WP-06 foi feita no app real (execução 2 de 10 de D-09, `Planning/wp06-run.md`): Task `BLOCKED` após duas tentativas, aprovada pela tela. O caso positivo real (agente que corrige e passa) continua impossível pelas permissões do Claude Code. Na mesma execução o fechamento da janela deixou o app vivo sem janela (ver `wp06-run.md`).
- **Config:** **Model:** Opus 5.5 · **Effort:** high · **Reason:** muda o contrato de conclusão (I5) e exige decisões de estado e de segurança. A implementação, depois do ADR, pode ser Sonnet 5.5 high.

### WP-08 — Fluxo do Stage B com dez execuções reais

- **Objetivo:** medir o fluxo completo e fechar o Stage B com dados.
- **Escopo:** dez tarefas simples em dois repositórios de teste, alternando Claude Code e OpenCode (D-09). Cenários: sucesso; falha de verificação; retry; cancelamento; reinício do Cortex no meio de uma tarefa.
  **Fora:** tarefas grandes; multiagente.
- **Aceite:** dez execuções com resultado, custo, tempo e intervenções. Critério de sucesso, fixado antes da execução: intervenção manual em no máximo 2 de 10 tarefas, e zero conclusões sem verificação. Zero órfãos. Falhas classificadas.
- **Validação:** roteiro manual com artefatos.
- **Dependências:** WP-03 e WP-07.
- **Config:** **Model:** Sonnet 5.5 · **Effort:** high · **Reason:** execução longa com análise de falhas; as decisões de desenho já foram tomadas.

### WP-09 — Validação com desenvolvedores (Stage C)

- **Objetivo:** dados sobre intervenções, uso recorrente e disposição a pagar.
- **Escopo:** recrutar 8 desenvolvedores Windows que já usam dois ou mais agentes. Cada um faz três tarefas reais na ferramenta atual e três no Cortex, com ordem alternada. Medir tempo, intervenções e resultado. Uso recorrente por 14 dias, com medição local e opt-in. Oferta de pré-venda reembolsável a 50 contatos.
  **Fora:** analytics de terceiros; onboarding elaborado; landing nova.
- **Limiares, fixados antes da coleta:**
  - Preferência: Cortex melhor em tempo ou intervenções em 6 ou mais de 8 participantes. Falha se 3 ou menos.
  - Recorrência: 5 ou mais de 8 usam em 3 ou mais dias por semana na semana 2. Falha se 2 ou menos.
  - Pagamento: 5 ou mais de 50 pagam (10%). Falha se menos de 2 (4%).
- **Aceite:** resultados comparados com os limiares; decisão de estágio registrada no Plan §6.
- **Validação:** registro com dados brutos.
- **Dependências:** WP-01 e WP-06 (confiabilidade mínima antes de pedir a outros que usem); WP-04 (documentação verdadeira).
- **Config:** **Model:** Sonnet 5.5 · **Effort:** medium · **Reason:** instrumentação e análise simples. A decisão é humana.

## Candidatos (sem obrigação; entram com evidência)

Mapeamento das sessões antigas: Plan §5.1.

| Candidato | Gatilho para promover |
| --- | --- |
| Segundo runtime (Codex ou OpenCode) | Stage B e C concluídos com decisão de continuar; escolha por dados |
| Execution Manager como entidade própria | Paralelismo real exigido por usuários |
| Dependências com paralelismo e limites de recursos | Mesmo gatilho do Execution Manager |
| Isolamento por worktree e file ownership | Conflito de arquivos observado em uso real |
| Comunicação entre agentes (Message Bus) | Caso de uso repetido que a delegação simples não resolve |
| Visão tipo Kanban | Estado de Task usado com frequência; sem UI paralela |
| CLI (`cortex`) | Automação recorrente demonstrada |
| Routing entre runtimes | Dois runtimes em uso, com critério de escolha claro |
| Spawning e autonomia | Permissões e quotas verificadas antes |
| Observabilidade e timeline | Diagnóstico de falhas em uso real exigir |
| Integrações (issues, CI) | Demanda explícita |
| CI de testes | Decisão após WP-05 |
| Assinatura de código do instalador | Antes de divulgação pública |
| Auditoria do OAuth remoto (ADR 0010) | Antes de divulgar acesso remoto |

## Referência: concluído

Concluído e verificado conforme §2 do Plan. Registros completos nos ADRs citados.
- Fundação, Agents, controle básico e terminal interativo: ADRs 0001, 0002, 0004 a 0006.
- MCP local e remoto: ADRs 0008 e 0010.
- Runtime adapters: ADR 0009.
- Orquestração básica (Objective, Tasks com tentativas, Agent `BUSY`): ADR 0011.
- Skills globais, hooks e behaviors: ADRs 0014 e 0016.
- Landing, janela sem moldura e instalador: ADRs 0007, 0012 e 0013.
- Instalador beta e configuração de CLIs: ADR 0015.
- Troca de workspace: ADR 0017.
- F-01, remoção de agente pelo card (QA 2026-10-17): ver D-04 no Plan.

## Próxima configuração

Ao concluir um pacote, deixe a linha de configuração do pacote seguinte.

**Próximo pacote recomendado:** nenhum definido aqui. WP-06 tem resultado registrado e WP-07 está implementado com pendências de validação (ver as entradas); WP-08/WP-09 dependem de decisão e de execuções reais. Escolha pelo estado real do repositório, não por este arquivo.


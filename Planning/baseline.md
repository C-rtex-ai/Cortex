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

| Passo | Resultado | Motivo |
| --- | --- | --- |
| Criar agente | PENDING: manual | Exige interagir com a janela do app real. Não executado nesta sessão. |
| Iniciar Claude Code até `READY` | PENDING: manual | Depende do passo anterior. |
| Ver saída | PENDING: manual | Depende do passo anterior. |
| Parar | PENDING: manual | Depende do passo anterior. |
| Zero processos órfãos | PENDING: manual | Depende do passo anterior. |

Nenhum passo foi marcado como PASS: nada foi observado.

## Lacunas conhecidas

- Roteiro de regressão do app real não executado (acima). Existe um caminho automatizável via CDP/WebView2 (ver notas do projeto), mas ele abre a janela na tela do usuário e exige build do host; ficou fora deste pacote.
- Nenhum teste com CLI real de modelo foi executado (sem gasto de tokens).
- Sem CI: execução apenas local, em uma máquina.
- Tempos incluem compilação incremental; o primeiro comando cargo após um `clean` será mais lento.

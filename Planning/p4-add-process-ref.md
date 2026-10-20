# P4: falha ao gravar a referência do processo de verificação

- **Data:** 2026-10-20
- **Commit base:** `6340c4e` (branch `feat/wp07-verificacao-evidencia`)
- **Referências:** `SPRINT_CORE_ORCHESTRATION.md` §3.2 (R3), §7 (P4), §11 (DA-1); ADR 0020, linhas 347–358.
- **Estado:** decidido. Em 2026-10-20, o usuário escolheu a opção (a) do DA-1: manter o comportamento. A decisão está na nota DA-1 do ADR 0020. O teste da §6 cobre a política, e nenhum comportamento mudou.

## 1. Pergunta

Em `crates/cortex-application/src/verification.rs:315-324`, se `add_process_ref` falha, o Verifier só registra `verification.not_recorded` e segue esperando o processo. A dúvida do R3 é se, sem essa referência, o recovery ainda encerra o processo de verificação por identidade, se a verificação fica `INTERRUPTED` e o que o usuário e o log mostram.

## 2. Existem dois registros, e só um é lido no boot

| | `processes.json` (`ProcessRecord`) | `Attempt.process_refs` (`objectives.json`) |
|---|---|---|
| Conteúdo | `process_id`, `session_id`, `agent_id`, `pid`, `os_created`, `executable`, `started_at` | lista de `ProcessId` |
| Quem grava | `LocalProcesses::run`, `crates/cortex-infrastructure/src/processes.rs:323-345` | `Orchestrator::add_process_ref` (`crates/cortex-domain/src/orchestrator.rs:203-221`) → `Attempt::add_process` (`crates/cortex-domain/src/task.rs:702-708`) |
| Quando | com o processo **suspenso** (`job::create_suspended`, `processes.rs:905`), antes de `main.resume()` (`processes.rs:346`) | depois de `processes.spawn` devolver o handle, com o processo já rodando (`verification.rs:314-317`) |
| Se a gravação falha | o processo é descartado e o spawn falha (`processes.rs:338-345`, `record_failed`), então a verificação vira `NOT_RUN` (`verification.rs:311-312`) | só `verification.not_recorded` (`verification.rs:318-322`), e a verificação segue |
| Quem lê | `reconcile_orphans`, no boot (`processes.rs:207-270`) | só a apresentação: `AttemptDto` (`apps/desktop/src-tauri/src/dto.rs:469-470`) e a ferramenta MCP (`crates/cortex-mcp/src/tools.rs:882`) |

### Quem lê `process_refs`

Busca exaustiva (`graft grep "process_refs|add_process_ref"`). Fora dos testes:

- **Escrita:** `Task::push_attempt` (`task.rs:676`, valor inicial no dispatch, `orchestration.rs:1204`), `add_process_ref` no dispatch (`orchestration.rs:1279`) e no Verifier (`verification.rs:317`).
- **Leitura:** `dto.rs:469-470` (UI) e `tools.rs:882` (MCP). Só exibição.

Recovery, `cancel_task`, `sweep`, `stop_agent_of_attempt`, `end_tree` e o Verifier não leem `process_refs`. O Verifier encerra a árvore pelo handle que tem em mãos (`verification.rs:357-379`).

## 3. O que o recovery faz sem a referência

Antes de tudo, o SO encerra a árvore junto com o Cortex: o Job de cada árvore é kill-on-close (ADR 0020, linha 349, e ADR 0019). O recovery cobre o caso em que essa contenção falhou.

Ordem em `Recovery::reconcile` (`crates/cortex-application/src/recovery.rs:75-147`):

1. **`processes.reconcile_orphans`** (`recovery.rs:76`). Lê todos os registros de `processes.json` (`processes.rs:211-214`) e chama `orphans::end_survivor` para cada um (`crates/cortex-infrastructure/src/orphans.rs:118-158`):
   - o pid não existe: `Gone`, e o registro é descartado (`process.record_dropped`);
   - abrir o pid é negado, ou o tempo de criação difere de `os_created`, ou o executável é outro: `Reused`, e o processo não é tocado;
   - senão, a árvore é encerrada: `Terminated`, com o evento `process.orphan_detected` e o log `process.orphan_terminated` (`processes.rs:225-239`).

   Essa etapa não consulta `objectives.json`. Um `processes.json` ilegível interrompe o recovery antes de qualquer Agent mudar (`processes.rs:211-214`, `unreadable_records` em `processes.rs:1121-1137`; teste `recovery.rs:319-329`).
2. **Agents ativos vão a `CRASHED(recovery.cortex_restart)`** (`recovery.rs:85-114`).
3. **`reconcile_after_restart`** (`orchestrator.rs:741-775`). A tentativa aberta vai a `CRASHED` com a causa `recovery.cortex_restart`. Na mesma mutação, `Attempt::finish` (`task.rs:713-734`) muda a verificação aberta (`PENDING` ou `RUNNING`) para `INTERRUPTED`. A regra olha o status da verificação e a causa, nunca `process_refs`.

O status `RUNNING` vem de `mark_verification_running` (`verification.rs:230-244`), uma escrita anterior e separada. Se ela falha, o Verifier não lança nada (`verification.rs:237-243`). Então, sempre que existe processo de verificação, `objectives.json` já tem a verificação aberta, e o recovery a fecha como `INTERRUPTED`.

**Evidência executável que já existe** (nenhuma depende de `process_refs`):

- `recovery_ends_a_live_orphan_and_what_it_started_and_a_second_run_finds_nothing`: `crates/cortex-infrastructure/tests/processes.rs:878-928`;
- `recovery_drops_a_record_of_a_gone_process_and_never_touches_a_reused_pid`: `processes.rs` (testes) `:931-973`;
- `a_record_that_cannot_be_read_stops_the_recovery_and_is_not_rewritten`: `:976-987`;
- I5 do kill test (a verificação `RUNNING` termina `INTERRUPTED`): `crates/cortex-bootstrap/tests/kill_recovery.rs:1653-1660`;
- `an_attempt_that_ends_another_way_ends_its_verification_as_it_says`: `orchestrator.rs:2875-2918`.

### Respostas

1. **O recovery encerra o processo por identidade sem a referência?** Sim. A prova é o `ProcessRecord` (pid + `os_created` + executável), gravado antes de o processo rodar. `process_refs` não participa.
2. **A verificação fica `INTERRUPTED`?** Sim, pelo `RUNNING` já gravado e pela causa `recovery.cortex_restart`.
3. **O que o usuário vê e o que o log registra:**
   - **Na falha:** log `Error` `verification.not_recorded` (módulo `application.verification`, campos `task_id`, `execution_id`, `fingerprint`, `code`: `verification.rs:318-322`, `427-432`). Nenhum evento e nada na UI.
   - **Fim natural** (aprovada, reprovada, timeout): `finish_verification` grava o veredito com `verification.process_id` (`verification.rs:348`, `orchestrator.rs:379`). A UI mostra o processo no registro da verificação, mas `process_refs` da tentativa não o lista.
   - **Fim por cancelamento, abort ou restart:** nenhum campo de `objectives.json` nomeia o processo de verificação, porque `verification.process_id` só é gravado no fim natural. O vínculo fica no `processes.json` (owner `session_id`/`agent_id`, os mesmos da tentativa) e, no boot, em `process.orphan_detected` e `process.orphan_terminated`, que trazem `process_id`, `pid`, `agent_id` e `session_id`.
   - **Store que continua falhando:** o `finish_verification` também falha, com um segundo `verification.not_recorded` (`verification.rs:395-411`), e o Agent é liberado mesmo assim (`verification.rs:253`). Quando o store volta, o `sweep` encerra a tentativa que ficou aberta (`orchestration.rs:1055-1101`).

## 4. A premissa do ADR 0020

Linha 357: "Uma morte entre o spawn e o registro do processo não acontece, porque o registro vem antes da retomada."

O registro que vem antes da retomada é o `ProcessRecord` do `processes.json` (`processes.rs:323-351`, comentário "Intent before effect"). Para ele, a premissa vale no código: o processo nasce suspenso, o registro é gravado, e só então vem o `resume`. Se a gravação falha, nada roda.

`process_refs` é gravado depois, com o processo já rodando (`verification.rs:315`). Uma morte nessa janela deixa a tentativa sem a referência, mas o recovery não precisa dela. A frase do ADR não diz de qual registro fala, mas está correta para o que o recovery usa.

O pressuposto do R3 ("o processo de verificação registrado é encerrado por identidade no boot") se confirma, via `processes.json`.

**Conclusão:** não é defeito de segurança. A falha de `add_process_ref` perde rastreabilidade em `objectives.json` (UI e MCP), não proteção. O Cortex continua encerrando só o que consegue provar, e essa prova está no `processes.json`.

## 5. O que cada opção do DA-1 muda

- **(a) Manter: registrar e seguir (hoje).** A verificação dá o seu veredito. O custo é um `process_refs` incompleto. Se a tentativa não terminar pelo caminho natural, `objectives.json` não nomeia o processo.
- **(b) Encerrar o processo e tratar como `NOT_RUN`.** O `NOT_RUN` também precisa ser gravado em `objectives.json`, o mesmo store que acabou de falhar:
  - se a falha persiste, (b) não grava nada a mais que (a) e cai no mesmo `sweep`;
  - se a falha foi transitória, (b) troca um veredito possivelmente válido por `NOT_RUN`, que bloqueia a Task na hora e exige uma pessoa (`a_verification_that_cannot_run_blocks_the_task_at_once_and_releases_the_agent_once`, `orchestration/tests.rs:1480`).

  O ganho de segurança é nulo, porque o recovery não depende da referência.

**Recomendação:** (a), com uma nota no ADR 0020 dizendo que "o registro" da linha 357 é o `processes.json` e que `process_refs` serve à rastreabilidade. A escolha é do usuário (DA-1).

## 6. Teste de caracterização

`a_process_ref_that_cannot_be_recorded_is_logged_and_the_verification_goes_on`, em `crates/cortex-application/src/orchestration/tests.rs` (módulo `verification`). Usa só os fakes que já existem: `VerificationGate` segura o Verifier depois do `RUNNING`, e `InMemoryObjectiveRepository::fail_writes` derruba só a escrita da referência. Ele prova que, hoje:

- a falha gera exatamente um `verification.not_recorded` com `storage.write_failed`;
- o processo continua vivo, o Verifier continua com a tentativa, e a verificação segue `RUNNING`;
- `process_refs` da tentativa não muda (não nomeia o processo de verificação);
- num fim que não é o natural (aqui, cancelamento), a árvore é encerrada pelo handle, `verification.process_id` fica `null` e o Agent é liberado uma vez.

O teste não cobre o boot real. Isso já está coberto pelos testes de infraestrutura e pelo kill test citados na §3.

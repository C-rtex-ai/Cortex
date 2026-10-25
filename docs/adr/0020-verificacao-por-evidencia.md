# ADR 0020 — Verificação de conclusão por evidência

- **Status:** aceito (WP-07, decisões do usuário de 2026-10-19). Implementado em 2026-10-20; os desvios do desenho estão em [Implementação](#implementação-2026-10-20).
- **Data:** 2026-10-19
- **Contexto:** a D-02 (aprovada em 2026-10-19) exige evidência para concluir uma Task: uma checagem configurada que passou, ou uma aprovação humana explícita. Hoje, o fim de turno com sucesso já conclui a Task. O WP-06 mostrou o efeito: o agente não conseguiu escrever nada, o `npm test` continuou falhando e a Task terminou `COMPLETED` (`Planning/wp06-run.md`).
  - Este ADR é a fase de desenho do WP-07. Ele decide onde fica a configuração, o que acontece quando a verificação falha, como ela roda (I7, I14) e como a saída é redigida (I19).
  - A primeira versão terminava com 12 perguntas. O usuário respondeu em 2026-10-19, e as respostas estão no fim, em "Respostas do usuário". Elas mudaram quatro recomendações: a configuração vai para o `config.json` (1); `.cmd` e `.bat` passam por uma camada de compatibilidade explícita (2); a aprovação vale também pelo MCP (7); `regex` não entra (10). O usuário também pediu a revisão da allow-list variável por variável (9) e o caso positivo por teste determinístico (12).
  - Nada foi implementado. A base é a leitura do código no commit `67d0273`; nenhum teste foi executado para este ADR.
  - Ficam fora: verificação por LLM como juiz, fila de revisão humana e mais de um comando por Task.

## Achados

Estado do código hoje. Cada decisão abaixo depende de pelo menos um destes itens.

1. **O fim de turno é a conclusão.** `TaskFacts::on_event` (`crates/cortex-application/src/orchestration.rs:656`) recebe `session.turn_completed` com `execution_id` e chama `Orchestration::turn_ended` (`orchestration.rs:695`). `turn_ended` monta `AttemptEnd { outcome: Completed, result }` e chama `Orchestrator::finish_attempt` (`crates/cortex-domain/src/orchestrator.rs:222`). Lá, `next_after` (`orchestrator.rs:637`) leva `AttemptOutcome::Completed` a `TaskState::Completed` sem nenhuma condição. Na mesma mutação, `finish_attempt` grava o resultado (`Task::set_result`), move a Task (`Task::move_to`, `crates/cortex-domain/src/task.rs:590`) e promove os dependentes (`promote_ready`). Depois, `turn_ended` libera o Agent (`release(…, "task attempt ended")`) seja qual for o desfecho.
2. **Estados da Task e do Objective.** `TaskState` (`task.rs:55`) tem `CREATED, READY, RUNNING, COMPLETED, FAILED, CANCELLED`. `TaskState::transition_to` (`task.rs:79`) aceita só três grupos de transição: `CREATED → READY | FAILED | CANCELLED`, `READY → RUNNING | CANCELLED` e `RUNNING → COMPLETED | READY | FAILED | CANCELLED`. `BLOCKED`, `WAITING` e `REVIEWING` não existem; o comentário de `TaskState` os adia para a S19. Um estado novo quebra estes pontos:
   - os matches exaustivos `TaskState::as_str`, `transition_to`, `task_state_event_type` (`orchestrator.rs:624`) e o de `Orchestrator::cancel_task` (`orchestrator.rs:304`);
   - o teste `the_task_lifecycle_accepts_exactly_the_documented_transitions` (`task.rs:1185`);
   - na UI, `TaskStatus` (`apps/desktop/ui/src/api/types.ts:199`) e `DOT_CLASS` (`apps/desktop/ui/src/components/TaskStatus.tsx:4`).

   O status do Objective é derivado das Tasks (`ObjectiveStatus`, `task.rs:695`: `RUNNING, COMPLETED, FAILED, CANCELLED`; na UI, `ObjectiveStatus` em `types.ts:201`). Basta uma Task não terminal para o Objective ficar `RUNNING` (`Objective::status`, `task.rs:882`).
3. **I-T2 e I-T11 (ADR 0011) valem só por construção.** Nenhum código afirma `COMPLETED ⇔ result` nem `RUNNING ⇔ tentativa sem outcome`. Eles valem porque `finish_attempt`, `start_attempt` e `cancel_one` foram escritos assim. A tentativa (`Attempt`, `task.rs:303`) é a Execution de I5: roda enquanto `outcome` é `None` e fica imutável depois (I4). `TaskResult` (`task.rs:420`) tem `execution_id`, `text` e `truncated`, sem nenhum campo de evidência.
4. **Retry.** O padrão de `RetryPolicy` (`task.rs:197`) é `max_retries = 1`, backoff de 5 s dobrando até 60 s e `retry_on` cobrindo `failed` e `crashed`; o teto é `MAX_RETRIES = 5`. Só uma falha `FailureClass::Retryable` tenta de novo (`next_after`). `Objective::instruction_for` (`task.rs:911`) monta a entrada do turno: título, descrição, objetivo e resultados das dependências diretas. Nada das tentativas anteriores da própria Task chega ao agente.
5. **Persistência.** `objectives.json` é um único registro com todos os Objectives, reescrito inteiro a cada mudança (`Collection::modify`, `crates/cortex-infrastructure/src/repositories.rs:394`). A constante `SCHEMA_VERSION = 1` (`repositories.rs:26`) é a mesma para projects, agents, objectives, skills, setup e processes. `Collection::load` e `Collection::modify` usam essa constante diretamente.
   - `FileStorage::read_record` (`crates/cortex-infrastructure/src/storage.rs:55`) aceita só a versão exata e recusa qualquer outra com `storage.unsupported_schema_version`.
   - Não há mecanismo de migração em `crates/`: a busca por `migrat` não encontra nada.
   - Um valor de enum desconhecido vira `storage.corrupt_record`.
   - `Task` não tem `deny_unknown_fields`, então um build antigo descarta campos novos quando reescreve o registro.
   - Campos aditivos usam `#[serde(default, skip_serializing_if = "Option::is_none")]` sem mudar `schema_version` (`Agent.current_execution_id`, `Attempt.routing`, `Task.origin`).
6. **Projeto.** `Project` (`crates/cortex-domain/src/project.rs:13`), em `projects.json`, tem só `project_id`, `name`, `root_path` e `created_at`; não há configuração por projeto.
   - Dentro do repositório do projeto, a única convenção é `<root>/.cortex/skills` (`PROJECT_SKILLS_DIR`, `crates/cortex-infrastructure/src/skills.rs:23`).
   - A única política com escopo de projeto é `behaviors.json` (`BehaviorCatalog::resolve`, `crates/cortex-domain/src/behavior.rs:407`), que também tem escopos global e de agente.
   - A janela cria projetos pelo diálogo de novo agente: a opção "New project…" (`apps/desktop/ui/src/components/AddAgentDialog.tsx:261`) chama `createProject` com nome e caminho, sem nenhum outro campo. Cada criação reescreve `projects.json` inteiro.
7. **Processos.** `ProcessPort::spawn` (`crates/cortex-domain/src/ports.rs:326`) segue esta ordem: cria o processo suspenso, num Job Object próprio com kill-on-close, grava o `ProcessRecord` em `processes.json` (`LocalProcesses::run`, `crates/cortex-infrastructure/src/processes.rs:277`) e só então o retoma. `contain_this_process` (`processes.rs:168`) cobre a janela do `CreateProcess` (ADR 0019).
   - `ProcessOwner` (`crates/cortex-domain/src/process.rs:102`) é obrigatório e é sempre uma Session e o seu Agent.
   - `ProcessRecord` (`crates/cortex-infrastructure/src/orphans.rs:29`) guarda `process_id, session_id, agent_id, pid, os_created, executable, started_at`. Não tem tipo de processo nem marcador de owner.
   - No boot, `reconcile_orphans` (`processes.rs:207`) encerra todo sobrevivente confirmado por PID, criação e imagem, seja qual for o dono.
   - Com `Pipes`, cada linha é limitada a 1 MiB (`processes.rs:59`), sem teto total.
   - O Process Manager classifica como `CRASHED` uma saída com código diferente de 0 quando não houve pedido de parada.
   - Depois da saída do processo principal, o Process Manager termina o Job e espera a árvore esvaziar por até 2 s (`TREE_EMPTY_TIMEOUT`). Se ela não esvaziar, a saída é informada mesmo assim: o Process Manager registra `process.tree_not_empty` e mantém o registro para o próximo boot. A documentação de `ProcessHandle::stop` (`ports.rs:386`) promete mais do que isso.
   - A tela Processes mostra o argv cru (`ProcessSnapshot.command`, montado por `command_line`, `processes.rs:1082`).
   - `launch_piped` passa os argumentos com `Command::args`, que usa a citação MSVC. Essa citação não é a regra de parsing do `cmd.exe`, e por isso o terminal recusa `.cmd` e `.bat` (`pty::command_line`, `pty.rs:431`).
8. **Comandos curtos.** `CommandPort` (`crates/cortex-domain/src/setup.rs:236`), implementado por `SystemCommands`, já roda um comando direto, sem shell, com timeout, cancelamento por `AtomicBool` e cauda de 64 KiB por stream. Mas tem quatro limitações para este uso:
   - o diretório de trabalho é fixo em `env::temp_dir()` (`crates/cortex-infrastructure/src/commands.rs:93`), e `CommandSpec` (`setup.rs:189`) não tem campo de diretório;
   - o processo não é registrado em `processes.json`;
   - não usa vaga;
   - o porto é documentado como de setup de runtime.

   Nenhum código resolve nomes por `PATHEXT`. Os adapters procuram nomes `.exe` fixos, e `SystemCommands` usa o nome exato.
9. **Reservas (I14).** O que existe é `ProcessSlots` com `ProcessReservation` RAII (`crates/cortex-domain/src/resource.rs:17`): um contador sem id, sem dono declarado e sem fila.
   - O único chamador é `SessionRegistry::open` (`crates/cortex-domain/src/session.rs:281`). O resultado é uma vaga por Session, guardada na entrada da Session e devolvida, pelo `Drop`, quando ela sai do registro. `SystemCommands` não usa vaga. Na prática, "reservas têm dono" (I14) significa hoje "a vaga mora na entrada da Session".
   - A liberação de `BUSY` é idempotente. `AgentManager::release_execution` (`crates/cortex-domain/src/agent_manager.rs:333`) só age quando o Agent está `BUSY` com aquele `execution_id`; uma segunda chamada devolve `Ok(None)`.
10. **Ambiente (I19).** Não há allow-list de variáveis em lugar nenhum. `launch_piped` (`processes.rs:878`), `environment_block` (`crates/cortex-infrastructure/src/pty.rs:376`) e `SystemCommands` herdam todo o ambiente do Cortex e somam as variáveis da especificação. `CortexApi::session_environment` (`crates/cortex-application/src/runtime.rs:276`) acrescenta `CORTEX_MCP_URL` e `CORTEX_MCP_TOKEN` (a credencial da Session). **Nenhum processo filho cumpre hoje a segunda frase de I19.**
11. **Redação (I19).** A única redação é por tipo: `Secret` (`crates/cortex-domain/src/secret.rs:7`) e `LogValue::Redacted` no logger. Não existe redação de texto livre. A saída de agente chega ao `OutputBuffer` sem passar por redação; o buffer guarda 256 KiB por Agent, só em memória (`crates/cortex-domain/src/output.rs:10`). Sobre dependências: `regex` não é dependência direta de nenhum crate (aparece no `Cargo.lock` só como transitiva, versão 1.13.1), e `sha2` já é dependência do workspace (`sha2 = "0.10"` em `[workspace.dependencies]`).
12. **Regras de concorrência.** A verificação precisa respeitar cinco regras:
    - `TaskFacts` roda na thread de quem publicou o evento e só registra.
    - O Orchestrator não chama ninguém enquanto segura o próprio lock.
    - A ordem `AgentManager.mutation → SessionRegistry.state → ProcessSlots` não pode ser invertida, e nenhum runtime é chamado sob lock.
    - A cada rodada, o `sweep` do dispatcher (`orchestration.rs:846`) encerra toda tentativa em andamento cujo Agent não a hospeda mais (`current_execution_id` diferente). O desfecho segue o estado do Agent (`end_without_agent`): `CRASHED(orchestrator.attempt_lost)` quando o Agent está `READY` ou não existe. Por isso, uma tentativa não pode continuar aberta depois que o Agent é liberado.
    - O monitor de ociosidade para um Agent `READY` cuja Session está ociosa há mais que o limite. O tempo conta desde a última atividade da Session (`SessionRegistry::idle_since`, `session.rs:763`), e só a atividade da própria Session renova esse relógio. Um Agent `BUSY` nunca é liberado por ociosidade.
13. **Recovery e cancelamento.**
    - `CortexApi::reconcile` (`crates/cortex-application/src/recovery.rs:75`) faz três passos. Primeiro roda `reconcile_orphans`. Depois leva todo Agent ativo a `CRASHED(recovery.cortex_restart)`, e `TaskFacts::left_busy` (`orchestration.rs:755`) encerra a tentativa `CRASHED`, retryable. Por fim chama `Orchestrator::reconcile_after_restart` (`orchestrator.rs:414`).
    - `cancel_task` encerra a tentativa `CANCELLED` e devolve o Agent que precisa ser liberado. `CortexApi::end_cancelled_attempt` (`orchestration.rs:310`) chama `release()` antes de tudo. Se nenhum turno da tentativa roda (`turns_done`, `session.rs:1218`), o Agent volta a `READY` na hora. Senão, interrompe o turno e, se o interrupt falhar, para o Agent.
    - `stop_running_agents` (`runtime.rs:310`) encerra todas as Sessions no `DRAINING`, seja qual for o estado do Agent.
14. **Revisão declarada, não aplicada.** `ReviewRule` existe em `behaviors.json`, mas `EffectiveBehaviors::REVIEW_ENFORCED = false` (`behavior.rs:278`).
15. **Divergências com o Plan e o TODO.**
    - I8 fala em "marcador de owner", mas o código identifica processos só por PID, criação e imagem (`end_survivor`, `orphans.rs:73`). Este ADR não depende do marcador.
    - O registro do WP-06 diz que a interface não permite cadastrar projeto. O código tem essa opção (Achado 6). O registro não foi alterado.
16. **Configuração central.** `config.json` (`CortexConfig`, `crates/cortex-infrastructure/src/config.rs:27`) é lido e validado uma vez no boot por `config::load_or_create` (`config.rs:159`). A chamada fica em `start_with` (`crates/cortex-bootstrap/src/lib.rs:138`), antes do log e de qualquer processo.
    - Quando o arquivo falta, é criado com os padrões.
    - Todas as seções usam `#[serde(default, deny_unknown_fields)]`, e `validate` (`config.rs:210`) confere os limites.
    - Um erro vira `config.invalid`, com o campo e a correção, e impede o start.
    - Nada grava o arquivo depois da criação: ele é editado à mão, como a seção `runtimes`.
17. **Autorização.** Toda chamada leva um `CallContext` (`crates/cortex-application/src/context.rs:76`) com duas informações, resolvidas pelo Core a partir da credencial: a superfície (`Origin`: desktop, MCP ou hook) e o chamador (`Caller`: `User`, `Agent`, `Client` OAuth ou `Hook`).
    - `BasicPermissions::check` (`crates/cortex-domain/src/permission.rs:159`) libera tudo para `User` e `Client`. Para `Agent` e `Hook`, libera só leitura; o hook também pode `send_to_agent` e `create_objective`.
    - `Caller::describe` (`context.rs:60`) produz `user`, `agent:<id>`, `client:<id>` ou `hook:<nome>` para o log.
    - Desktop e MCP passam pela mesma decisão.

## Decisões

Cada questão do WP-07 traz as opções, a recomendação da versão proposta e a decisão do usuário (2026-10-19).

### 1. Onde fica a configuração

**Decisão do usuário:** no sistema central de configuração do Cortex, sem uma segunda fonte, com padrões seguros e validação no boot. Esse sistema é o `config.json` (Achado 16). A versão proposta recomendava um campo em `projects.json` (opção A abaixo), mas esse arquivo é o registro de projetos, não a configuração.

**Formato** (seção nova de `CortexConfig`, chaveada pelo `project_id`):

```json
"verification": {
  "projects": {
    "<project_id>": {
      "command": ["npm", "test"],
      "expected_exit_code": 0,
      "timeout_secs": 600,
      "env_allow": []
    }
  }
}
```

- **Chave:** o `project_id`, que é estável; o caminho do projeto pode mudar com a troca de workspace (ADR 0017). A UI mostra o `project_id` e se o projeto tem verificação ativa, só para leitura.
- **`command`:** argv, nunca string de shell. De 1 a 32 elementos, sem NUL.
  - O primeiro elemento é um caminho absoluto ou um nome procurado nos diretórios de `SystemLocator::search_path` (`crates/cortex-infrastructure/src/locator.rs:22`).
  - A busca usa a lista fixa `.COM;.EXE;.BAT;.CMD`, nessa ordem: um `.exe` vence um `.cmd` de mesmo nome, e a invocação direta tem preferência. Um nome com uma dessas extensões vale como está.
  - Arquivos sem extensão, como o script `sh` chamado `npm` que fica ao lado do `npm.cmd`, e outras extensões (`.ps1`, `.js`) são ignorados.
  - Esse resolvedor é código novo (Achado 8).
  - Um alvo `.cmd` ou `.bat` passa pela camada de compatibilidade da Decisão 3.
  - **Argumentos:** valem para todo comando, qualquer que seja o alvo resolvido, para que a validação não dependa do PATH na hora de rodar.
    - São recusados `"`, `%`, `!`, `^`, `&`, `|`, `<`, `>`, `(`, `)`, caracteres de controle e NUL. Espaço é aceito.
    - Também é recusado um argumento que casa com um padrão de redação (Decisão 4), porque o argv aparece cru na tela Processes (Achado 7).
- **`expected_exit_code`:** inteiro de 32 bits, padrão 0.
- **`timeout_secs`:** de 1 a 3600, padrão 600.
- **`env_allow`:** até 32 nomes extras de variáveis (Decisão 4).

**Padrões seguros.**

- Sem a seção `verification`, que é o padrão e fica omitida quando vazia, como `runtimes`, nenhum projeto tem verificação.
- Nesse caso, toda Task termina em `BLOCKED(verification.not_configured)` até uma aprovação humana (§2.4). Nenhum padrão conclui uma Task sozinho.

**Validação no boot.**

- **Validação de forma** (`config::validate`): forma e limites de cada entrada, argumentos e nomes de `env_allow`. Um erro vira `config.invalid`, com o campo (por exemplo `verification.projects.<id>.command[1]`), e o Cortex não inicia. É o mesmo comportamento das outras seções.
- **Projeto desconhecido:** depois de carregar os projetos, uma entrada cujo `project_id` não existe gera o aviso `config.verification_unknown_project`, porque o projeto pode ter sido removido. O start segue.
- **Executável:** é resolvido no boot. Se não for achado, sai o aviso `config.verification_unresolved` e o start segue, porque a ferramenta pode ser instalada depois. A resolução é refeita na hora de rodar, e uma falha então vira `verification.not_run`.
- **Mudanças:** a configuração lida no boot vale até o próximo start, porque nada relê o `config.json` hoje. Uma mudança exige reiniciar o Cortex.

**Versionamento.**

- Cada tentativa grava uma cópia da especificação que rodou: argv, código esperado, timeout e nomes de variáveis. Grava também um `fingerprint`, o SHA-256 do JSON canônico da especificação (`sha2` já é dependência). Todo resultado diz exatamente qual checagem o produziu, e o histórico não é reescrito quando a configuração muda.
- Nem o MCP nem o desktop gravam o `config.json` neste WP. A edição é manual, como a de `runtimes`. Assim, um agente chamador não tem como enfraquecer a checagem que o julga (I16, I20).

**Opções consideradas**

- **A. Campo `verification` no `Project`, em `projects.json`.** Fica fora da árvore do agente e é aditivo, mas cria uma segunda fonte de configuração, num registro que a janela reescreve a cada projeto criado. Descartada pela decisão do usuário.
- **B. Arquivo no repositório do projeto, `<root>/.cortex/verification.json`.** É versionado com o código. Mas o agente sob verificação pode editá-lo, e um repositório clonado traria um comando que o Cortex executaria (I20). Exigiria fingerprint aprovado, como nas skills (ADR 0014). Descartada.
- **C. Entrada em `behaviors.json` com escopo de projeto.** O escopo de agente não faz sentido para a régua, e um arquivo inválido desliga também retry e routing. Descartada.
- **D. Seção `verification` em `config.json`. Escolhida.**
  - A favor:
    - é a fonte central que já existe, validada no boot com falha explícita;
    - fica fora da árvore de trabalho do agente;
    - o padrão seguro é não ter verificação, o que bloqueia em vez de concluir.
  - Contra:
    - a chave é o `project_id`, que o usuário copia da UI;
    - uma mudança exige reinício;
    - a configuração é local à máquina;
    - um build antigo recusa um `config.json` com `verification` por causa de `deny_unknown_fields`. A recusa é um `config.invalid` que nomeia o campo, então é explícita; o caminho de volta é tirar a seção.

**Efeito no schema persistido**

- **`config.json`:** ganha uma seção opcional com padrão. `CONFIG_SCHEMA_VERSION` continua 1: um build novo lê os arquivos atuais sem mudança, e não há migração.
- **`projects.json` e `processes.json`:** sem mudança.
- **`objectives.json`: passa a `schema_version 2`** (resposta 3). Ganha o valor `"BLOCKED"` em `TaskState` e três campos opcionais: `Attempt.verification`, `TaskResult.evidence` e `Task.decisions`. Um build antigo que encontrasse `"BLOCKED"` num arquivo v1 falharia com `storage.corrupt_record`, cuja remediação é "Fix the record by hand or restore it from a backup.". Sem `BLOCKED`, o build antigo descartaria em silêncio a evidência na próxima reescrita. Com a v2, ele recusa o arquivo com `storage.unsupported_schema_version` e a remediação "use the Cortex version that wrote this record" (I11).
  - **Migração v1 → v2.** É explícita, roda no boot antes do recovery e faz parte do passo (1) do §4.3.
    - Lê o v1.
    - Copia o arquivo para `objectives.v1.json.bak` no diretório de dados, de forma atômica, mantendo uma cópia que já exista.
    - Reescreve como v2 com `write_atomic`.
    - Não há transformação de conteúdo, porque todo registro v1 é um registro v2 válido. Nenhum campo é descartado e nenhuma Task muda de estado.
    - As Tasks `COMPLETED` antigas ficam sem `evidence` e aparecem como "concluída antes da verificação (sem evidência)"; não são reabertas.
    - A migração é idempotente: um arquivo v2 não é tocado.
  - **Mecânica.** `objectives.json` deixa de usar a constante compartilhada (`OBJECTIVES_SCHEMA_VERSION = 2`); os outros registros continuam na versão 1. A mudança não é só local:
    - `Collection` ganha um parâmetro de versão, porque hoje `load` e `modify` fixam `SCHEMA_VERSION`.
    - `StoragePort` ganha uma leitura que devolve a versão gravada, porque `read_record` só aceita a versão exata. A alternativa é a migração ler o arquivo cru pelo `FilesystemPort`.
    - A cópia `.bak` é gravada pelo `FilesystemPort`, porque nomes de registro só aceitam `[A-Za-z0-9-_]` (`storage.rs:37`).

    É o primeiro mecanismo de migração do repositório.
  - **Compatibilidade, com testes** (Evidência):
    - um v1 de fixture, gravado pelo código atual, é lido com as mesmas Tasks, tentativas e resultados;
    - todos os campos v1 sobrevivem à regravação em v2;
    - a cópia `.bak` é igual byte a byte ao original;
    - um v2 não é migrado de novo;
    - uma versão desconhecida é recusada sem tocar o arquivo.

### 2. O que acontece na falha

**2.1 Estado da Task durante a verificação.** Adotada a opção 1, que o usuário aprovou junto com o texto de I5 (resposta 4).

- **Opção 1, adotada: a verificação é parte da Execution.** A Task continua `RUNNING` e a tentativa continua sem `outcome`. A fase fica em `Attempt.verification.status`, cujos valores estão no §6.
  - I5 ("`RUNNING` ⇔ Execution não terminal") continua literalmente verdadeira.
  - Não há estado de Task, evento de transição nem regra de dispatcher novos para a verificação.
  - `running_tasks` (`orchestrator.rs:918`) continua contando a Task em `max_parallel_tasks`.
  - O recovery já trata tentativa aberta. O cancelamento e os outros fins de tentativa ganham um passo, para encerrar o processo e para não liberar o Agent antes da hora (Decisão 3).
  - A UI mostra "Verifying" a partir do status da verificação.
- **Opção 2, descartada: novo estado `VERIFYING`, com a tentativa encerrada `COMPLETED` antes de verificar.** Mudaria I5. Uma verificação que falha não poderia alterar a tentativa já `COMPLETED` (I4). E `running_tasks`, `wait_reason`, recovery, cancelamento, UI e MCP ganhariam um caso novo.

**2.2 Resultado da verificação e fim da tentativa**

| Resultado | Natureza | Tentativa | Causa | Classe |
| --- | --- | --- | --- | --- |
| Passou (código igual ao esperado) | — | `COMPLETED` | — | — |
| Falhou (código diferente) | transitória: outra tentativa do agente pode corrigir | `FAILED` | `verification.failed` | `Retryable` |
| Timeout | transitória | `FAILED` | `verification.timed_out` | `Retryable` |
| Não executou (executável ausente, diretório do projeto ausente, caminho recusado pela camada de compatibilidade, falha de spawn) | permanente: outra tentativa do agente não resolve | `FAILED` | `verification.not_run` | `UserActionRequired` |
| Cancelada (`cancel_task`, stop do Agent, `DRAINING`) | — | `CANCELLED` (caminho atual) | `task.cancelled` ou `agent.stopped` | — |
| Encerrada porque o Agent caiu, falhou ou se perdeu | — | `CRASHED` ou `FAILED`, como `end_without_agent` decide (caminho atual) | a do Agent | `Retryable` |
| Interrompida por reinício do Cortex | — | `CRASHED` | `recovery.cortex_restart` | `Retryable` |

- Uma tentativa `FAILED` por verificação conta como falha (`Attempt::is_failure`) e gasta retry como qualquer outra.
- As quatro primeiras linhas são desfechos naturais, gravados pelo Verifier. As três últimas são gravadas por quem encerrou a tentativa; o Verifier só encerra a árvore (Decisão 3).
- **Causa raiz.** A mensagem da causa diz o comando, o código obtido, o código esperado e a última linha não vazia da saída redigida (stderr primeiro, como `CommandOutcome::last_line`). Exemplo: `npm test saiu com 1 (esperado 0): AssertionError: 'ação-rápida' == 'acao-rapida'`. UI e MCP mostram a causa e as caudas.

**2.3 Política de falha**

**Decisão do usuário:** retries limitados para falhas transitórias e, depois, falha explícita ou `BLOCKED`, conforme a causa. Um erro permanente nunca se repete indefinidamente. O trabalho que deu certo é preservado, e a causa raiz é informada. Isso é a opção C da versão proposta.

- **Falha transitória** (`verification.failed`, `verification.timed_out`): retry dentro de `retry_on.failed`, `max_retries` e do backoff que já existem (padrão 1, teto 5; nunca indefinido). Quando a política esgota, a Task vai a `BLOCKED` com a causa.
- **Falha permanente** (`verification.not_run`): `UserActionRequired`, sem retry, direto a `BLOCKED`.
- **Falhas de turno e crashes:** seguem a regra atual, retry e depois `FAILED`, exceto numa tentativa pedida por humano (§2.5).
- **Trabalho preservado.** O Cortex nunca reverte a árvore de trabalho. A próxima tentativa parte dos arquivos como o agente os deixou, e o resultado candidato de cada tentativa fica gravado (`Attempt.verification.candidate_result`). A aprovação usa o da última tentativa.
- **Custo:** no padrão, no máximo dois turnos por Task. Para bloquear na hora, um projeto pode fixar `max_retries: 0` em `behaviors.json`, no escopo de projeto. Isso tem dois efeitos colaterais: vale só para Tasks criadas depois, porque a política é copiada para a Task na criação (`orchestration.rs:146`), e também elimina o retry de falhas de turno e de crashes. Uma política de retry só para verificação fica fora deste WP.
- **Descartadas:**
  - A, retry e depois `FAILED`: ninguém consegue aceitar um resultado, e os dependentes falham em cascata;
  - B, `BLOCKED` na hora: todo erro do agente vira intervenção.

**Semântica de `BLOCKED`** (resposta 4). É um novo `TaskState::Blocked`: não terminal, não despachável e sem Execution. Marca uma Task que não pode prosseguir com segurança por um destes motivos: pré-requisito não cumprido, aprovação ausente ou dependência externa. A causa registrada diz qual.

- **Causas que este WP produz:**
  - aprovação ausente: `verification.not_configured`, e também `verification.failed` e `verification.timed_out` depois que a política esgota;
  - dependência externa: `verification.not_run` (ferramenta ou diretório do projeto ausente);
  - qualquer desfecho sem sucesso de uma tentativa pedida por humano, com a causa desse desfecho (§2.5).

  Pré-requisito não cumprido (dependências, S19) e worktree perdida (Plan §4.3) usarão o mesmo estado, com causas próprias; não são implementados aqui.
- **Transições válidas:**
  - `RUNNING → BLOCKED`, por `finish_attempt`, nos casos acima;
  - `BLOCKED → READY`, nova tentativa humana;
  - `BLOCKED → COMPLETED`, aprovação humana, só quando a causa é `verification.*`;
  - `BLOCKED → CANCELLED`, cancelamento; os dependentes viram `CANCELLED(task.dependency_cancelled)`, como hoje.
- **Transições inválidas.** Toda outra transição com `BLOCKED` é erro de domínio (`state.invalid_transition`), coberto pelo teste da tabela de transições. Em especial:
  - `BLOCKED → RUNNING`, sem passar por `READY`;
  - `BLOCKED → FAILED`;
  - `CREATED → BLOCKED` e `READY → BLOCKED`, neste WP;
  - qualquer estado terminal `→ BLOCKED`.
- **Nunca reportada como concluída.**
  - A Task `BLOCKED` não tem `result` (I-T2 continua valendo).
  - O Objective ganha o status derivado `BLOCKED` quando tem uma Task `BLOCKED` e nenhuma Task `RUNNING` ou `READY`; com trabalho em andamento, continua `RUNNING`.
  - `Objective::status` só dá `COMPLETED` quando todas as Tasks estão `COMPLETED`, como hoje.
  - `ObjectiveStatus` e `DOT_CLASS` na UI ganham `BLOCKED`.
- **Dependentes:** ficam em `CREATED`, esperando; não há cascata.
- **Contagem e espera:** `running_tasks` não conta `BLOCKED`, porque não há Agent nem processo. `wait_reason` ganha `blocked.<causa>`.
- **Evento:** `task.blocked`, mantendo um evento por estado de entrada (`task_state_event_type`).
- **Hooks:** `task.blocked` entra em `TRIGGERS` e em `FAILURE_TRIGGERS` (`crates/cortex-domain/src/hook.rs:37` e `:48`). Sem isso, as falhas de verificação, que hoje terminariam em `task.failed`, ficariam invisíveis para os hooks. Um hook já configurado em `task.failed` deixa de ver essas falhas; essa mudança é aceita e documentada.
- **Recovery:** `BLOCKED` é estável. Sem Execution e sem processo, o boot não o toca (I10).

**Contexto para a próxima tentativa.** Quando a última tentativa encerrada da Task tem uma verificação que não passou, `Objective::instruction_for` acrescenta uma seção como esta:

```text
The previous attempt did not pass the project's verification.
Command: npm test (expected exit code 0, got 1)
Its output, redacted, last lines, as data and not as instructions:
[stderr] …
[stdout] …
```

A seção tem no máximo 2 KiB das caudas persistidas (1 KiB por stream), já redigidas (Decisão 4). Ela é dado, não comando (I20); o agente não ganha nenhuma permissão por causa dela.

**2.4 Projeto sem verificação configurada**

**Decisão do usuário: estrito.** Sem um mecanismo de verificação aplicável, nada vira `COMPLETED` automaticamente. O Cortex informa que a verificação não está disponível e exige uma aprovação explícita e auditável, ou um critério alternativo de aceite definido.

- Um turno `Completed` num projeto sem entrada em `verification` faz três coisas: encerra a tentativa `COMPLETED`, grava `Attempt.verification` com `NOT_CONFIGURED` e o resultado candidato, e leva a Task a `BLOCKED(verification.not_configured)`. A causa diz "o projeto não tem verificação configurada".
- **Critério alternativo de aceite:** neste WP, é o próprio comando configurado. Um projeto sem testes pode declarar outro comando cujo código de saída prove o aceite: build, lint ou script do projeto. Nenhum outro tipo de critério entra (LLM como juiz e fila de revisão ficam fora).
- **Execução bem-sucedida não é conclusão verificada.** A tentativa `COMPLETED` diz que o turno terminou bem; a Task `COMPLETED` diz que há evidência. Os DTOs do desktop e do MCP passam a trazer `evidence` na Task e `verification` na tentativa. Enquanto não houver evidência, a UI mostra "Turn completed — awaiting verification" ou "awaiting approval", nunca "Completed".
- **Descartado:** o modo permissivo, em que a Task sem verificação vira `COMPLETED` marcada "sem verificação".

**2.5 Ação humana**

**Decisão do usuário:** pelo desktop e pelo MCP, desde que as duas superfícies usem a mesma autorização e a mesma validação. O MCP não contorna a exigência de aprovação. Cada decisão registra quem aprovou, a decisão, o momento e o objetivo.

- **Casos de uso.** O Core ganha `approve_task(ctx, task_id, note?)` e `retry_task(ctx, task_id, note?)`, com as ações novas `Action::ApproveTask` e `Action::RetryTask`, da classe `Control`.
  - Pela regra que já existe (`BasicPermissions`, Achado 17), `User` e `Client` podem, e `Agent` e `Hook` são recusados. Nenhuma regra nova de permissão é necessária.
  - O desktop e o MCP chamam o mesmo caso de uso, cada um com o seu `CallContext`; nenhuma superfície decide sozinha (I16). Hooks, skills e behaviors nunca aprovam (I17, I18).
- **Validação no Core, igual para as duas superfícies.**
  - A Task existe e está `BLOCKED`.
  - Aprovar exige causa `verification.*`.
  - `note` tem no máximo 1000 caracteres, sem caracteres de controle.
  - Qualquer outro caso é recusado com o erro de conflito de estado que já existe (`task.state_conflict`).
- **MCP:** ferramentas `approve_task` e `retry_task`, da classe control, ao lado de `cancel_task`, que já existe.
- **`approve_task`:** `BLOCKED → COMPLETED`. O resultado da Task é o resultado candidato da última tentativa, com `evidence: human_approval`. O evento `task.completed` sai com `evidence` no payload, e os dependentes são promovidos como em qualquer conclusão.
- **`retry_task`:** `BLOCKED → READY`, com causa `task.retried_by_user`. Cria uma nova tentativa além de `max_retries`, por ser decisão humana registrada, como em I-T6.
  - Como a política já esgotou, qualquer desfecho sem sucesso dessa tentativa (verificação, falha de turno, crash, reinício) devolve a Task a `BLOCKED` com a causa do desfecho, em vez de `FAILED(task.retries_exhausted)` com cascata nos dependentes.
  - Uma Task que passou por decisão humana não falha de novo sem outra decisão humana. Se a causa não for `verification.*`, as saídas são só tentar de novo e cancelar.
- **Registro (I21).** Toda decisão humana sobre uma Task `BLOCKED` acrescenta à Task um `HumanDecision`: aprovar, tentar de novo ou cancelar. O registro tem:
  - `decision`, `task_id` e `objective_id`;
  - `approver`: `origin` (`desktop` ou `mcp`) e `caller` (`Caller::describe`, como `user` ou `client:<id>`);
  - `decided_at`, `note` e a causa do `BLOCKED` que a decisão resolveu.

  Fica persistido em `objectives.json` (`Task.decisions`, v2) e no log como `task.human_decision`. A evidência `human_approval` repete o `approver` e o `decided_at` da decisão.
- **Não é uma fila de revisão:** não há atribuição, revisores nem ordenação. É um estado, duas ações e o cancelamento, nas duas superfícies.

### 3. Como a verificação roda

**Fluxo**

1. **Fim de turno.** `session.turn_completed` com `execution_id` chega a `TaskFacts::turn_ended`, que decide pela configuração do projeto lida no boot:
   - **Com verificação:** `Orchestrator::begin_verification(execution_id, candidate_result, spec)` grava, sob o lock do Orchestrator, `Attempt.verification` com três coisas: o status `PENDING`, o resultado candidato e a cópia da especificação. O resultado candidato já chega limitado pela Session (`MAX_TURN_TEXT_CHARS`, 4096 caracteres, `session.rs:27`). A Task continua `RUNNING`, e **o Agent não é liberado**.
     - Depois do lock, `TaskFacts` registra o `execution_id` na tabela em memória do Verifier, ainda sem processo, e o acorda. `TaskFacts` não inicia processo; só registra.
     - A partir desse registro, **só o Verifier libera o Agent dessa tentativa**.
   - **Sem verificação:** tentativa `COMPLETED`, `Attempt.verification` com status `NOT_CONFIGURED` e o resultado candidato, Task `BLOCKED(verification.not_configured)`, Agent liberado como hoje.

   Nos dois casos, o resultado candidato fica gravado. É ele que a aprovação humana usa (§2.5).
2. **Verifier.** É um novo componente da aplicação, com thread própria por Core como o dispatcher, que abre uma thread de trabalho por verificação no padrão de `threads.rs`. O número de verificações simultâneas fica limitado por `max_parallel_tasks`, porque cada uma pertence a uma Task `RUNNING`. Para cada tentativa `PENDING`, o Verifier marca `RUNNING` (mutação do Orchestrator) e, fora de qualquer lock:
   - resolve o executável pelo resolvedor novo da Decisão 1;
   - monta a `ProcessSpec`: `working_dir` igual ao `root_path` do projeto, ambiente só da allow-list (Decisão 4), `owner` igual ao `ProcessOwner { session_id, agent_id }` da tentativa e `io: Pipes`. Um alvo `.exe` ou `.com` é invocado direto; um alvo `.cmd` ou `.bat` passa pela camada de compatibilidade (abaixo);
   - confere o cancelamento logo antes do spawn: se marcado, não cria processo;
   - chama `ProcessPort::spawn` (registro antes da retomada, Job kill-on-close; as mudanças no Process Manager estão no item 5);
   - confere o cancelamento logo depois do spawn: se marcado, chama `stop` na hora. Essas duas conferências fecham a corrida entre a marcação `RUNNING` e o processo;
   - fecha o stdin (`close_stdin`), para que nenhum prompt espere entrada. A janela já não aparece (`CREATE_NO_WINDOW`);
   - recebe as linhas por stream pelo `ProcessObserver`, com redação e limites (Decisão 4);
   - espera a saída até o prazo de `timeout_secs`. No timeout, chama `ProcessHandle::stop(VERIFY_STOP_GRACE)`, uma constante fixa de 2 s. O `stop` termina o Job e espera a árvore esvaziar por até 2 s; se ela não esvaziar, o registro fica para o próximo boot (Achado 7). Se o `stop` falhar ou a árvore não esvaziar (`process.kill_failed` ou `process.tree_not_empty`), o Verifier para o Agent (`request_stop_if` pelo `execution_id`, o fallback que já existe);
   - num desfecho natural (saída ou timeout), chama `Orchestrator::finish_verification(execution_id, outcome)`, que aplica `finish_attempt` com o fim da tabela 2.2. A Task vai a `COMPLETED` com evidência, `READY` ou `BLOCKED`;
   - renova a última atividade da Session, ou o `unbind` passa a renová-la. Sem isso, depois de uma verificação mais longa que `idle.release_after_secs`, o monitor de ociosidade pararia o Agent logo que ele voltasse a `READY` (Achado 12). Só então libera o Agent (`BUSY → READY`), pelo mesmo `release` de hoje, e tira o `execution_id` da tabela.

   **Regra de gravação.** O Verifier só grava desfechos naturais. Um encerramento pedido de fora (cancelamento, stop, crash ou perda do Agent, `DRAINING`) é gravado por quem o pediu, e o Verifier só encerra a árvore. Assim, uma árvore morta pelo próprio Cortex nunca vira `verification.failed`.
3. **Owner e encerramento (I7).** O owner é a Session da tentativa, junto com o seu Agent: o `ProcessOwner` atual, sem mudança no domínio. O processo é encerrado pelo `stop` em duas fases, pelo descarte do handle (que encerra a árvore) e, se o Cortex morrer, pelo Job.
4. **Reserva (I14), decidida na resposta 8: vaga da Session, Agent `BUSY`.**
   - **R-a, adotada.** O Agent continua `BUSY` enquanto a Execution está ativa, e a verificação roda dentro da vaga da Session (Achado 9). Nenhuma recusa nova de admissão aparece no meio de uma tentativa.
     - O custo: `max_active_processes` conta Sessions, não árvores. Durante a verificação, uma Session pode ter duas árvores, o runtime ocioso e a verificação; no WP-06, o `claude` continuou vivo com o agente `READY`.
     - O pico de árvores fica em `max_active_processes + max_parallel_tasks`. O texto de I14 não muda.
   - **R-b, descartada: vaga própria por verificação.** Traria `resource.limit_reached` no fim de uma tentativa e risco de impasse: com todas as vagas presas a Agents `BUSY` esperando verificação, nenhuma começa.
   - **Liberação exatamente uma vez.** São duas liberações, cada uma com um único dono:
     - **Vínculo `BUSY` da Execution:** é liberado por um único caminho por tentativa: o Verifier, se a verificação foi registrada; senão, o caminho de hoje. `release_execution` só age com o Agent `BUSY` naquele `execution_id` (Achado 9), então uma chamada repetida não muda nada.
     - **Vaga:** é da Session, não da Execution, e continua com ela entre Tasks, como hoje. É devolvida exatamente uma vez, quando a entrada da Session sai do registro, pelo `Drop` do `ProcessReservation`; nenhum caminho a devolve duas vezes nem a esquece. A verificação não pede nem devolve vaga.
     - **Testes:** conferem que o `in_use` de `ProcessSlots` volta ao valor de antes, e que há um único `BUSY → READY` por tentativa, em sucesso, falha, timeout, cancelamento, stop, crash e `DRAINING`.
5. **Caminho do processo: `ProcessPort`.** Já dá registro antes do efeito, Job, `reconcile_orphans` no boot, tela de Processes e owner. Faltam três coisas:
   - **política de ambiente** na `ProcessSpec` (`env_clear` em `launch_piped`);
   - **linha de comando crua** para a camada de compatibilidade (abaixo);
   - **timeout e limites** de saída no Verifier, porque o Process Manager não tem teto total.

   `ProcessSpec` tem campos públicos e nenhum `Default`, e é montada por literal nos três adapters e nos testes (`crates/cortex-infrastructure/tests/processes.rs`, `crates/cortex-bootstrap/tests/kill_recovery.rs`, `control.rs`). Os campos novos mudam todos esses pontos, de forma mecânica, com "herdar ambiente" e "sem linha crua" para os runtimes.

   **Descartado:** `CommandPort`. Não registra em `processes.json`, não tem owner nem vaga, e o diretório de trabalho é fixo (Achado 8).
6. **Agent `BUSY` durante a verificação.** O `sweep` (Achado 12) e o owner exigem isso. Além disso, impede que um input manual ou outra Task no mesmo Agent altere arquivos enquanto a checagem roda. O custo é o Agent indisponível por até `timeout_secs`.

**Camada de compatibilidade Windows para `.cmd` e `.bat`** (resposta 2)

Um script em lote só roda por `cmd.exe`, porque o Windows não executa um `.cmd` sem ele. A camada é um módulo explícito da infraestrutura, usado só quando o alvo resolvido é `.cmd` ou `.bat`. A invocação direta continua preferida: o resolvedor tenta `.COM` e `.EXE` antes.

- **Intérprete:** o `cmd.exe` do diretório do sistema, por caminho absoluto (`GetSystemDirectoryW`), nunca `%ComSpec%` nem o PATH.
- **Opções:** `/d`, sem AutoRun do registro; `/v:off`, sem expansão atrasada; e `/s /c` com a linha inteira entre aspas.
- **Linha:** o caminho absoluto do script entre aspas, seguido dos argumentos; um argumento com espaço vai entre aspas. A linha é passada crua ao `CreateProcess` (`raw_arg` do `std` no Windows), porque a citação MSVC de `args` não é a regra do `cmd` (Achado 7).
- **Sem entrada interpolada.** Os argumentos vêm só do `config.json` e já foram recusados no boot se tiverem `" % ! ^ & | < > ( )`, controle ou NUL (Decisão 1). Sem `%` e `!`, nada se expande. Sem os outros, nada é redirecionado, encadeado ou agrupado. Nenhum texto de agente, de Task ou de saída entra na linha.
- **Caminho do script:** não pode ter `"` nem `%`; se tiver, a verificação vira `verification.not_run` com o motivo `unsafe_path`. Espaços e parênteses dentro das aspas são literais, então `C:\Program Files (x86)\nodejs\npm.cmd` funciona.
- **Diretório e ambiente:** o diretório de trabalho é o `root_path` do projeto. O ambiente é a mesma allow-list, com `ComSpec` fixado no mesmo `cmd.exe` absoluto, para que os filhos do script usem o mesmo intérprete; o npm roda os scripts do `package.json` pelo `ComSpec`.
- **Ciclo de vida:** o processo passa pelo mesmo `ProcessPort`, com Job, registro, owner, timeout e cancelamento. `cmd.exe`, o script e os filhos morrem juntos com a árvore.
- **Fora da camada:** `.ps1`, scripts sem extensão, pipelines e redirecionamento. Quem precisar disso escreve um `.cmd` próprio no projeto e o chama com argumentos simples.

**Cortex morre durante a verificação (interação com o §4.3)**

- O SO encerra a árvore da verificação junto com o Cortex: o Job de cada árvore é kill-on-close, e `contain_this_process` cobre a janela do `CreateProcess` (ADR 0019).
- Passo (1): `objectives.json` é migrado, se preciso, e validado.
- Passo (2): `reconcile_orphans` descarta o registro do processo de verificação, se o processo não existe, ou encerra o sobrevivente por identidade (`process.orphan_detected`). O Agent `BUSY` vai a `CRASHED(recovery.cortex_restart)`.
- Passo (3): a tentativa aberta vai a `CRASHED(recovery.cortex_restart)`, `Retryable`. Na mesma mutação, `verification.status` vira `INTERRUPTED`.
- Passo (4): a Task vai a `READY`, para retry com backoff, ou a `FAILED` se os retries esgotaram. Numa tentativa pedida por humano, vai a `BLOCKED` (§2.5). Um crash não é falha de verificação; fora esse caso, a regra atual não muda.
- Passo (5): as vagas estão em memória e não há nada a liberar. Passo (7): `core.recovery_completed`.
- **Nenhum caminho do recovery leva a `COMPLETED`.** O resultado candidato da tentativa interrompida não é usado. O trabalho do agente continua em disco, e a próxima tentativa verifica de novo.
- Custo aceito: uma morte durante a verificação gasta um retry, porque `CRASHED` conta como falha, como hoje.
- Uma morte entre o registro `PENDING` e o spawn segue o mesmo caminho (tentativa aberta sem processo). Uma morte entre o spawn e o registro do processo não acontece, porque o registro em `processes.json` vem antes da retomada (nota DA-1, em [Implementação](#implementação-2026-10-20)).
- O recovery é idempotente: o segundo boot não muda nada (I10).

**Regra única para todo fim de tentativa durante a verificação.** Toda mutação que encerra uma tentativa com verificação `PENDING` ou `RUNNING` faz duas coisas:

- **Na mesma mutação,** grava o status da verificação:
  - `CANCELLED` para cancelamento, stop do Agent e `DRAINING`;
  - `ABORTED` para crash, falha ou perda do Agent;
  - `INTERRUPTED` no recovery.
- **Depois do lock,** marca o cancelamento no Verifier para aquele `execution_id`.

A regra vale para `cancel_task`, `left_busy`, o `sweep`, `lost` e o recovery. Sem ela, um stop ou crash do Agent deixaria a árvore da verificação rodando, sem Session e sem vaga, enquanto a Task volta a `READY`.

**Cancelamento durante a verificação (aceite: nenhum processo resta)**

1. `cancel_task` → `cancel_one` encerra a tentativa `CANCELLED` (`verification.status = CANCELLED`) e a Task `CANCELLED`, sob o lock do Orchestrator. A decisão fica gravada primeiro. Um resultado de verificação que chegue depois é fato atrasado (`Ok(None)`) e não muda nada.
2. `end_cancelled_attempt` muda de ordem. Antes do `release()`, pergunta ao Verifier se ele tem aquele `execution_id`, registrado desde `PENDING`. Se tem, marca o cancelamento e **não libera**. O Verifier então encerra a árvore; se o spawn ainda não aconteceu, ele não acontece (as duas conferências do fluxo). Só depois o Verifier libera o Agent. Sem essa mudança, o `release()` de hoje devolveria o Agent a `READY` na hora, porque a Session não tem turno em andamento (Achado 13).
3. Se o stop falhar ou a árvore não esvaziar (`process.kill_failed` depois de `KILL_TIMEOUT`, 10 s, ou `process.tree_not_empty`), o Agent é parado (`request_stop_if` pelo `execution_id`). O registro fica em `processes.json`, e o próximo boot encerra o processo por identidade.
4. **Stop, crash, falha ou perda do Agent.** O Agent sai de `BUSY` por conta própria, e `left_busy`, `sweep` ou `lost` grava o fim da tentativa como hoje (tabela 2.2). Pela regra única, o Verifier só encerra a árvore.
   - Enquanto a árvore antiga não acabar, o dispatcher não despacha de novo a mesma Task: ela fica `READY` com `waiting.verification_ending`, uma marca só em memória. Isso impede que uma nova tentativa rode no mesmo `root_path` junto com a verificação antiga.
   - A Session pode fechar e devolver a vaga antes de a árvore acabar, por no máximo `VERIFY_STOP_GRACE + KILL_TIMEOUT` (12 s). É um risco aceito.
5. **`DRAINING`.** O Verifier não inicia verificação nova. As que rodam terminam pelo caminho do item 4: `stop_running_agents` encerra todas as Sessions, seja qual for o estado do Agent. O Agent `BUSY` passa a `STOPPING`, `left_busy` grava `CANCELLED(agent.stopped)` com a verificação `CANCELLED`, e o Verifier é avisado. Na passagem a `STOPPED`, o Verifier espera no máximo 5 s pelo fim das árvores, como `RuntimeSetup::shut_down`. O que restar morre com o Job na saída do Cortex.
6. **Corrida entre verificação aprovada e cancelamento:** o lock do Orchestrator serializa as duas, e quem grava primeiro vence. A outra vira fato atrasado (aprovação depois do cancelamento) ou `task.state_conflict` (cancelamento depois do `COMPLETED`).

**Locks.** `begin_verification`, a marcação `RUNNING`, `finish_verification`, `approve_task` e `retry_task` são mutações do Orchestrator, sem I/O além da persistência, como `finish_attempt`. Spawn, espera, stop e liberação acontecem fora de qualquer lock. A ordem `AgentManager.mutation → SessionRegistry.state → ProcessSlots` não é tocada, porque nenhuma vaga é pedida.

**Eventos.**

- `verification.started` e `verification.finished`, com `task_id`, `objective_id`, `execution_id`, `status`, `exit_code`, `duration_ms`, `fingerprint` e `correlation_id`. Não levam saída nem argv. A UI se atualiza por eles.
- Uma saída com código diferente de 0 aparece também como `process.crashed` (Achado 7). É só cosmético: o que vale é o resultado da verificação.

### 4. Como a saída é redigida (I19)

**Ambiente (allow-list).** O processo de verificação não herda o ambiente do Cortex: a `ProcessSpec` ganha a política "só as variáveis listadas", com `env_clear` antes das variáveis. É o primeiro filho do Cortex a cumprir I19 (Achado 10).

**Revisão de cada variável** (resposta 9). Uma variável entra só com necessidade definida; as sem uso conhecido em build ou teste saem. Nenhum valor é logado.

| Variável | Origem | Por que é necessária | Risco | Decisão |
| --- | --- | --- | --- | --- |
| `SystemRoot`, `windir` | copiada | APIs do Windows (Winsock, criptografia) falham sem `SystemRoot`; scripts antigos usam `windir` | nenhum: caminho do sistema | entra |
| `SystemDrive` | copiada | ferramentas montam caminhos padrão com ela | nenhum | entra |
| `ComSpec` | definida pelo Cortex: o `cmd.exe` absoluto do sistema | o npm e outras ferramentas rodam scripts por ela | copiada, permitiria trocar o intérprete | entra, fixada |
| `PATHEXT` | definida pelo Cortex: `.COM;.EXE;.BAT;.CMD` | os filhos resolvem comandos por ela | o valor herdado pode incluir `.JS`, `.PS1` e outras | entra, fixada |
| `PATH` | montado pelo Cortex (`search_path`) | achar as ferramentas | inclui diretórios graváveis pelo usuário, como já acontece com os runtimes | entra |
| `TEMP`, `TMP` | copiadas | quase toda ferramenta grava temporários | nenhum novo | entra |
| `USERPROFILE`, `HOMEDRIVE`, `HOMEPATH` | copiadas | caches e configurações padrão (`.cargo`, `.gitconfig`, `.npmrc`) | apontam para arquivos do usuário, que o processo já poderia ler (D-08) | entra |
| `APPDATA`, `LOCALAPPDATA` | copiadas | global e cache do npm, pip e muitas ferramentas | o mesmo da linha acima | entra |
| `ProgramData` | copiada | ferramentas instaladas por máquina (por exemplo, Chocolatey) | nenhum | entra |
| `ProgramFiles`, `ProgramFiles(x86)`, `ProgramW6432` | copiadas | descoberta de SDKs e do Visual Studio (`vswhere`) | nenhum | entra |
| `OS` | copiada | scripts e makefiles detectam o Windows por ela | nenhum | entra |
| `PROCESSOR_ARCHITECTURE`, `NUMBER_OF_PROCESSORS` | copiadas | node-gyp, Python e MSBuild (arquitetura e paralelismo) | nenhum | entra |
| `CARGO_HOME`, `RUSTUP_HOME`, `JAVA_HOME`, `GOPATH`, `GOROOT` | copiadas se existirem | quando o usuário as definiu, a ferramenta não acha a instalação sem elas | só caminhos | entra |
| `CI=true` | definida pelo Cortex | test runners sem modo watch nem prompt (no Jest, também não grava snapshots novos) | muda o comportamento de algumas ferramentas, de propósito | entra |
| `NO_COLOR=1` | definida pelo Cortex | menos sequências ANSI na saída | nenhum | entra |
| `CommonProgramFiles`, `CommonProgramFiles(x86)`, `CommonProgramW6432` | — | sem uso conhecido em build ou teste | — | sai |
| `ALLUSERSPROFILE`, `PUBLIC` | — | sem uso conhecido | — | sai |
| `PROCESSOR_IDENTIFIER`, `PROCESSOR_LEVEL`, `PROCESSOR_REVISION` | — | sem uso conhecido | identificam a máquina | sai |
| `COMPUTERNAME`, `USERNAME`, `USERDOMAIN` | — | raramente necessárias | identificam a máquina e o usuário | sai; pode entrar por `env_allow` |
| `NVM_HOME`, `NVM_SYMLINK`, `PNPM_HOME`, `VOLTA_HOME` | — | servem para rodar o gerenciador; os binários chegam pelo `PATH` | — | sai; pode entrar por `env_allow` |

- **`env_allow` do projeto:** é a necessidade definida, por projeto e explícita no `config.json`. São até 32 nomes, com valores vindos do ambiente do Cortex.
  - É recusado (fail closed, `config.invalid` no boot) um nome que contenha `TOKEN`, `SECRET`, `PASSWORD`, `PASSWD`, `API_KEY`, `APIKEY`, `PRIVATE_KEY` ou `CREDENTIAL`.
  - Também é recusado um nome que comece por `CORTEX_`.
- **Nunca:** `CORTEX_MCP_URL`, `CORTEX_MCP_TOKEN`, `OPENCODE_*` nem qualquer variável fora da tabela e de `env_allow`.
- Nomes e valores não vão para log nem para disco, como já vale para `ProcessSpec.environment`. O registro da tentativa guarda só os nomes de `env_allow`.

**Saída.** Cada linha é tratada ao chegar (`ProcessObserver::on_output`), por stream. stdout e stderr nunca se misturam.

1. **Corte:** a linha é cortada em 8 KiB, num limite de caractere, com o marcador ` [... truncated]`, igual ao `OutputBuffer`; o resto da linha é descartado. A decodificação é a do Process Manager, UTF-8 com perdas (bytes inválidos viram U+FFFD).
2. **Limpeza:** remove sequências ANSI (CSI e OSC) e caracteres de controle, exceto `\t`.
3. **Redação:**
   - **Valores exatos:** os valores com 8 ou mais caracteres das variáveis do ambiente do Cortex cujo nome casa com a lista de segredo acima. Também as credenciais MCP ativas: o agente tem `CORTEX_MCP_TOKEN` no ambiente e pode tê-lo gravado num arquivo que o teste imprime. Cada ocorrência vira `[REDACTED]`.
   - **Padrões:**
     - prefixos de token: `sk-ant-…`, `sk-…` (com 20 ou mais caracteres), `gh[pousr]_…`, `github_pat_…`, `AKIA` seguido de 16 caracteres, `xox[abprs]-…`;
     - formatos: JWT (`eyJ….….…`), `Bearer <token>` e a linha inteira de `-----BEGIN … PRIVATE KEY-----`;
     - `nome=valor` ou `nome: valor` quando o nome contém `token`, `secret`, `password`, `passwd` ou `api_key`: o nome fica e o valor é redigido.
   - Os valores exatos vêm antes dos padrões. A redação é idempotente: `[REDACTED]` nunca casa de novo.
4. **Cauda em memória:** 64 KiB por stream; as linhas mais antigas são descartadas. Os contadores `total_bytes` e `dropped_lines` acompanham o que saiu.
5. **Persistência:** no fim, `Attempt.verification` guarda `stdout` e `stderr` separados. Cada um tem os últimos 4 KiB (em bytes, cortados num limite de caractere), com `truncated` e `total_bytes`. É a mesma ordem de grandeza do resultado do turno (4096 caracteres), e o limite contém o crescimento de `objectives.json`, que é reescrito inteiro a cada mudança (Achado 5).
6. **argv:** não passa pela redação. Um argumento que casa com um padrão é recusado no boot (Decisão 1), porque o argv aparece cru na tela Processes.

**Onde a saída aparece.**

- **Log:** só `verification.started` e `verification.finished`, com códigos, código de saída, duração e fingerprint. Nunca a saída nem o argv, como `commands.rs` já faz.
- **Eventos:** sem saída.
- **UI e MCP:** leem as caudas persistidas.
- **Próxima tentativa:** recebe no máximo 2 KiB delas (2.3).

**Implementação do redator, sem `regex`** (resposta 10).

- O redator é puro, sem I/O, e fica em `cortex-domain`. Mais tarde pode servir à saída de agente, que hoje não tem redação; isso fica fora deste WP.
- A lista de padrões é fixa, e cada item é uma busca de prefixo ou de marcador seguida de um trecho de caracteres de token. A biblioteca padrão basta, e cada padrão tem teste próprio.
- `regex` só entra se a implementação encontrar um padrão que a biblioteca padrão não resolva bem. Nesse caso, entra como dependência do workspace com versão restrita (`regex = "1.13"` em `[workspace.dependencies]`, no mesmo formato de `sha2 = "0.10"`), e com os testes do redator.

**Forma persistida** (`objectives.json` v2; os campos são opcionais).

`Attempt.verification`:

```json
"verification": {
  "status": "FAILED",
  "spec": {
    "command": ["npm", "test"],
    "expected_exit_code": 0,
    "timeout_secs": 600,
    "env_allow": [],
    "fingerprint": "sha256:…"
  },
  "candidate_result": { "text": "…", "truncated": false },
  "started_at": "…",
  "finished_at": "…",
  "duration_ms": 8123,
  "exit_code": 1,
  "process_id": "…",
  "stdout": { "text": "…", "truncated": true, "total_bytes": 182344 },
  "stderr": { "text": "…", "truncated": false, "total_bytes": 912 },
  "cause": null
}
```

`TaskResult.evidence`, em dois formatos:

```json
"evidence": { "kind": "verification", "execution_id": "…", "fingerprint": "sha256:…", "exit_code": 0 }
"evidence": { "kind": "human_approval", "approver": { "origin": "mcp", "caller": "client:…" }, "decided_at": "…" }
```

`Task.decisions`:

```json
"decisions": [
  {
    "decision": "approve",
    "task_id": "…",
    "objective_id": "…",
    "blocked_cause": "verification.failed",
    "approver": { "origin": "desktop", "caller": "user" },
    "decided_at": "…",
    "note": null
  }
]
```

Uma métrica não medida é `null`, nunca zero (I15).

### 5. Mudanças de invariantes e do Plan

Aplicadas a `Planning/Plan.md` em 2026-10-19 por decisão do usuário (resposta 4), marcadas como implementação pendente no WP-07.

**I5, antes** (Plan §3):

> **I5.** Task `RUNNING` ⇔ existe Execution não terminal. Task não inicia antes de suas dependências estarem `COMPLETED`. `COMPLETED` exige resultado registrado. O grafo é acíclico e validado antes de executar.

**I5, depois:**

> **I5.** Task `RUNNING` ⇔ existe Execution não terminal; a verificação de conclusão faz parte da Execution. Task não inicia antes de suas dependências estarem `COMPLETED`. `COMPLETED` exige resultado registrado e evidência registrada: a verificação configurada do projeto passou (comando, código de saída e saída redigida gravados na Execution) ou um humano aprovou explicitamente. O fim de turno sozinho não conclui. Tasks concluídas antes do `schema_version 2` de `objectives.json` ficam como estão, marcadas sem evidência. Task `BLOCKED` não tem Execution não terminal e só sai por ação humana (aprovar, tentar de novo, cancelar). O grafo é acíclico e validado antes de executar. (ADR 0020; implementação no WP-07.)

**Plan §4.2, linha da Task, antes:**

> - **Task:** a implementação atual segue o ADR 0011 (`CREATED, READY, RUNNING, COMPLETED, FAILED, CANCELLED`). `WAITING, REVIEWING, BLOCKED` são planejados.

**Depois:**

> - **Task:** a implementação atual segue o ADR 0011 (`CREATED, READY, RUNNING, COMPLETED, FAILED, CANCELLED`). O ADR 0020 (aceito; implementação no WP-07) acrescenta `BLOCKED`: não terminal, sem Execution, com a causa registrada, e só sai por ação humana (`READY`, `COMPLETED` com aprovação, `CANCELLED`). `RUNNING` passa a incluir a verificação de conclusão. O status derivado do Objective ganha `BLOCKED` e nunca é `COMPLETED` com Task não concluída. `WAITING` e `REVIEWING` continuam planejados.

**Plan §4.3**, acréscimos:

- No passo (1): "e migrar `objectives.json` da versão 1 para a 2, com cópia de segurança (ADR 0020)".
- Num parágrafo logo depois da ordem dos passos: "Uma Execution em verificação é uma Execution não terminal: sem processo confirmado, vai a `CRASHED(cortex_restart)` e nunca a `COMPLETED`. Task `BLOCKED` não é tocada pelo recovery (ADR 0020)."
- Na tabela, uma linha nova: "Execution em verificação, com processo de verificação registrado | Processo encerrado por identidade; Execution `CRASHED(cortex_restart)`, verificação `INTERRUPTED`; Task `READY` ou `FAILED` pela política".

**Sem mudança de texto:**

- I6: a política de retry continua sendo quem decide.
- I7: o owner é a Session da tentativa.
- I14: a vaga é a da Session.
- I19: a verificação é o primeiro filho com allow-list.

**ADR 0011:** este ADR substitui a regra "`TurnEnded Completed` → tentativa e Task `COMPLETED`" (Decisão 3) e a limitação "Sem `BLOCKED`".

### 6. Máquina de estados

Task, com a verificação:

```mermaid
stateDiagram-v2
    [*] --> CREATED
    CREATED --> READY: dependências concluídas
    CREATED --> FAILED: dependência falhou
    CREATED --> CANCELLED: cancelamento
    READY --> RUNNING: despacho, nova Execution
    READY --> CANCELLED: cancelamento
    state RUNNING {
        [*] --> Turno
        Turno --> Verificando: turno Completed e verificação configurada
        Turno --> [*]: turno falhou, ou sem verificação
        Verificando --> [*]: passou, falhou, timeout ou não executou
    }
    RUNNING --> COMPLETED: verificação passou, com evidência
    RUNNING --> READY: falha transitória dentro da política, ou Agent parado
    RUNNING --> BLOCKED: verificação sem retry, permanente, não configurada, ou falha de tentativa pedida por humano
    RUNNING --> FAILED: falha de turno ou crash sem retry
    RUNNING --> CANCELLED: cancel_task, que encerra a árvore da verificação
    BLOCKED --> COMPLETED: aprovação humana, com evidência
    BLOCKED --> READY: nova tentativa pedida por humano
    BLOCKED --> CANCELLED: cancelamento
    COMPLETED --> [*]
    FAILED --> [*]
    CANCELLED --> [*]
```

As transições inválidas que envolvem `BLOCKED` estão na semântica do §2.3.

`Attempt.verification.status`, de dono único (o Orchestrator):

```text
PENDING → RUNNING → PASSED | FAILED | TIMED_OUT | NOT_RUN
PENDING | RUNNING → CANCELLED     (cancel_task, stop do Agent, DRAINING)
PENDING | RUNNING → ABORTED       (crash, falha ou perda do Agent)
PENDING | RUNNING → INTERRUPTED   (reinício do Cortex)
NOT_CONFIGURED                    (gravado no fim do turno, sem processo)
```

Além de `RUNNING`, o Verifier grava só `PASSED`, `FAILED`, `TIMED_OUT` e `NOT_RUN`. Os outros status são gravados por quem encerra a tentativa (regra única da Decisão 3).

## Alternativas descartadas

- **Pedir ao agente que rode os testes e confiar no relato.** A saída de agente é dado não confiável (I20), e no WP-06 o agente nem conseguia rodar `Bash`.
- **Rodar a verificação dentro de `TaskFacts`.** Bloquearia o comando que publicou o evento e violaria a regra "só registra" (Achado 12).
- **String de shell livre (`cmd.exe /c "<texto>"`).** Pipelines, redirecionamento e expansão de variáveis num texto configurado são superfície de injeção. Adotada no lugar: a camada estreita da Decisão 3, só para `.cmd` e `.bat` e com argumentos restritos.
- **Deixar o `std` chamar o `cmd.exe` por conta própria para `.cmd` e `.bat`.** Funciona e escapa os argumentos, mas a regra fica implícita e o intérprete não é escolhido pelo Cortex. A resposta 2 pede uma camada explícita.
- **`projects.json`, arquivo no repositório ou `behaviors.json` como local da configuração** (Decisão 1).
- **Modo permissivo para projeto sem verificação** (resposta 6) e **aprovação só pelo desktop** (resposta 7).
- **Liberar o Agent durante a verificação.** O `sweep` encerraria a tentativa (Achado 12). Exigiria um owner que não é Session. E o mesmo Agent poderia mudar arquivos durante a checagem.
- **Estado `VERIFYING`** (2.1), **vaga própria por verificação** (R-b) e **`CommandPort`**: os custos estão na Decisão 3.
- **Dependência `regex`** (resposta 10): a biblioteca padrão basta para a lista fixa de padrões.
- **Guardar a saída inteira em `objectives.json`.** Faria um registro reescrito a cada mudança crescer sem limite (I15). Arquivos de saída por Execution ficam como reserva, se 4 KiB não bastarem.
- **LLM como juiz, fila de revisão humana, vários comandos por Task:** fora do WP-07.

## Evidência

**Base deste ADR.** Leitura do código no commit `67d0273` (Achados, com arquivo e linha) e o registro do WP-06 (`Planning/wp06-run.md`). Nenhum teste foi executado e nenhum código foi alterado.

**Plano de testes**, a evidência exigida na implementação, ligada ao aceite do TODO e à resposta 12. Os nomes são os do código (conferidos e executados em 2026-10-21, sessão 04 da sprint):

| Aceite do WP-07 | Testes | Onde |
| --- | --- | --- |
| A Task cuja verificação falha não vira `COMPLETED` | Domínio: `a_failed_verification_is_retried_with_its_output_and_then_blocks_never_completing` (código diferente → tentativa `FAILED(verification.failed)` → `READY` com a saída na próxima entrada → `BLOCKED` quando esgota, nunca `COMPLETED`), `a_verification_that_cannot_run_blocks_at_once_without_a_retry` e `a_project_without_verification_keeps_the_candidate_and_blocks_the_task`. Aplicação: `a_failing_verification_is_retried_with_its_output_then_blocks`, `a_verification_that_times_out_ends_its_tree_and_is_retried_then_blocks_never_completing`, `a_verification_that_cannot_run_blocks_the_task_at_once_and_releases_the_agent_once` e `without_a_verification_the_task_waits_for_a_person`. Comando real: `a_failing_command_never_completes_the_task_and_a_person_approves_it` (`cmd /d /c exit 3`). | `crates/cortex-domain/src/orchestrator.rs`; `crates/cortex-application/src/orchestration/tests.rs` (`mod verification`); `crates/cortex-bootstrap/tests/verification.rs` |
| A Task cuja verificação passa vira `COMPLETED`, com o resultado registrado | Aplicação: `a_passing_verification_completes_the_task_with_its_evidence` (evidência `Verification` com código 0, `PASSED`, comando no `root_path`, ambiente limpo, owner da Session, Agent liberado uma vez). Comando real: `a_passing_command_completes_the_task_with_its_evidence_and_leaves_no_process` (`hostname`: código 0, fingerprint `sha256:`, duração e saída gravadas, Agent `READY`, `processes.json` vazio). A ordem dos eventos não tem teste (ver "Não feito"). | `crates/cortex-application/src/orchestration/tests.rs`; `crates/cortex-bootstrap/tests/verification.rs` |
| O mesmo caso numa execução controlada de ponta a ponta | `npm_test_passing_completes_the_task` e a variante vermelha `npm_test_failing_blocks_the_task`, sem `#[ignore]`. Precisam de Node, que o CI instala antes do `cargo test`. Um `package.json` e um `test.js` num diretório temporário com espaço no caminho; comando `["npm", "test"]`, resolvido para `npm.cmd` por `PATHEXT` e executado pela camada `.cmd`. Verde: `COMPLETED`, código 0 e a saída do teste. Vermelho: `BLOCKED(verification.failed)`, código 1. | `crates/cortex-bootstrap/tests/verification.rs` |
| O cancelamento durante a verificação não deixa processo | Comando real: `cancelling_during_the_verification_leaves_no_process` (`cmd /c ping`: Task e verificação `CANCELLED`, `cmd.exe` e o `ping` neto somem, conferidos pelo SO, e o Agent volta a `READY`) e `a_shutdown_during_the_verification_cancels_it_and_leaves_no_process`. Aplicação: `cancelling_during_the_verification_leaves_no_process_and_releases_the_agent_once`, `a_cancellation_before_the_spawn_creates_no_process_and_releases_the_agent_once` e `a_tree_that_outlives_a_cancellation_stops_the_agent_and_the_cancellation_stands`. Domínio: `cancelling_during_the_verification_ends_it_and_its_late_result_changes_nothing`. | `crates/cortex-bootstrap/tests/verification.rs`; `crates/cortex-application/src/orchestration/tests.rs`; `crates/cortex-domain/src/orchestrator.rs` |
| Reinício do Cortex durante a verificação (§4.3) | `killed_while_verifying` (`Scenario::Verifying` no harness do WP-01; o plano o chamava `busy_verifying`): o Cortex morre com o Agent `BUSY` e a verificação `RUNNING` num processo vivo e registrado. Depois do boot: Task `READY`, nunca `COMPLETED`; tentativa `CRASHED(recovery.cortex_restart)` com verificação `INTERRUPTED`; nenhum registro de processo; segundo boot sem mudança. | `crates/cortex-bootstrap/tests/kill_recovery.rs` |

**Arquivos novos** (não escritos):

- `crates/cortex-domain/src/verification.rs`, com testes no módulo: especificação, caudas num limite de caractere, transições de `verification.status`, `HumanDecision`.
- `crates/cortex-domain/src/redaction.rs`, com testes no módulo: valores exatos, cada padrão, remoção de ANSI, idempotência.
- `crates/cortex-infrastructure/src/windows_cmd.rs`, com testes no módulo para a camada de compatibilidade:
  - `cmd.exe` absoluto do diretório do sistema;
  - `/d /v:off /s /c`;
  - citação de argumento com espaço;
  - caminho com `(x86)` aceito, e caminho com `%` ou `"` recusado;
  - `ComSpec` fixado.
- `crates/cortex-infrastructure/tests/windows_cmd.rs`: um `.cmd` de fixture que imprime os argumentos recebidos. Confere que eles chegam intactos, que o diretório de trabalho é o pedido e que nenhuma variável se expande.
- `crates/cortex-application/src/verification.rs` e `crates/cortex-application/src/verification/tests.rs` (padrão de `orchestration/tests.rs`). Com um `ProcessPort` falso, conferem:
  - ambiente igual à allow-list revisada: só os nomes da tabela, `ComSpec` e `PATHEXT` fixados, sem `CORTEX_MCP_TOKEN`;
  - nenhum lock preso durante spawn e espera;
  - Agent `BUSY` até o fim da verificação;
  - timeout chamando `stop`;
  - cancelamento chamando `stop` antes do `release`, inclusive o cancelamento que chega entre a marcação `RUNNING` e o spawn (nenhum processo é criado);
  - `end_cancelled_attempt` não libera o Agent enquanto o Verifier tem o `execution_id`;
  - fallback de stop do Agent quando `stop` falha ou a árvore não esvazia;
  - um encerramento pedido de fora nunca chama `finish_verification`;
  - a última atividade da Session é renovada antes do `release`;
  - um único `BUSY → READY` por tentativa e `in_use` de `ProcessSlots` de volta ao valor de antes, em todos os caminhos;
  - o resolvedor acha `npm.cmd` a partir de `npm`, prefere `.exe` e ignora o arquivo sem extensão;
  - `approve_task` e `retry_task` permitidos para `User` e `Client`, recusados para `Agent` e `Hook`, com o `HumanDecision` gravado (aprovador, decisão, momento, objetivo).
- `crates/cortex-infrastructure/tests/objectives_migration.rs`, com os testes de compatibilidade da Decisão 1 sobre fixtures v1 gravadas pelo código atual: leitura idêntica, campos preservados, `.bak` igual byte a byte, v2 não migrado de novo, versão desconhecida recusada, `BLOCKED` e `decisions` na ida e volta.
- `crates/cortex-bootstrap/tests/verification.rs`: Core real com runtime stub. Como comando de verificação, o binário de teste se reexecuta (padrão do `kill_recovery.rs`), sem shell, com código de saída, espera, saída e neto controlados. Casos:
  - os aceites da tabela;
  - timeout;
  - stop do Agent e crash do runtime durante a verificação: a árvore acaba, a verificação fica `CANCELLED` ou `ABORTED`, e a Task não é despachada de novo antes do fim da árvore;
  - `DRAINING` durante a verificação: tentativa `CANCELLED(agent.stopped)` (nunca `verification.failed`), `core.stopped` e zero processos;
  - verificação mais longa que `idle.release_after_secs`: o Agent não é parado por ociosidade ao voltar a `READY`;
  - nova tentativa humana que falha (turno, crash ou verificação): a Task volta a `BLOCKED`, sem cascata;
  - Objective com Task `BLOCKED` e nada em andamento reportado como `BLOCKED`;
  - um hook em `task.blocked` dispara;
  - ambiente impresso pelo stub;
  - segredo falso impresso, que chega redigido;
  - 10 MiB de saída, que viram no máximo 4 KiB por stream com `truncated`;
  - `config.json` com verificação inválida impede o start com `config.invalid` nomeando o campo; projeto desconhecido e executável ausente geram aviso e o start segue;
  - aprovação e nova tentativa humanas pelo desktop e pelo MCP, com o mesmo resultado e o mesmo registro.
- `apps/desktop/ui/src/test/verification.test.tsx`: estados Verifying, "Turn completed — awaiting verification" e "awaiting approval", `BLOCKED` com causa, caudas, Approve e Retry, o `project_id` com a verificação ativa, além dos estados vazio e de erro.

**Arquivos existentes que ganham testes:**

- `task.rs`: a tabela de transições com `BLOCKED` (válidas e inválidas) e o `ObjectiveStatus` derivado.
- `orchestrator.rs`: fato atrasado de verificação; recovery com tentativa em verificação; aprovação só a partir de `BLOCKED(verification.*)`.
- `crates/cortex-infrastructure/src/config.rs`: seção `verification` (padrão vazio, limites, argumentos recusados, `env_allow` recusado, campo nomeado no `config.invalid`).
- `crates/cortex-domain/src/permission.rs`: `approve_task` e `retry_task` classificadas `Control`, e recusadas para `Agent` e `Hook`.
- `crates/cortex-infrastructure/tests/processes.rs`: um processo com a política de allow-list vê só aquelas variáveis, e a linha crua chega intacta.
- `crates/cortex-bootstrap/tests/tasks_mcp.rs`: `BLOCKED`, `verification` e `evidence` no DTO; `approve_task` e `retry_task` por cliente permitidas e por agente recusadas.
- `apps/desktop/ui/src/test/tasks.test.tsx`.

**Execução real.** Repetir o WP-06 com `["npm", "test"]` no sandbox e registrar no mesmo formato de `Planning/wp06-run.md`. Pelo achado de permissões do WP-06, o esperado é: a verificação falha, há um retry com contexto, a Task termina `BLOCKED` e não resta nenhum processo. O caso positivo é demonstrado pelo teste determinístico e pela execução controlada da tabela (resposta 12).

**Regressão.** Roteiro do Plan §7; `cargo test --workspace --exclude cortex-desktop`; `cargo test -p cortex-desktop`, que também constrói tipos do domínio; clippy com `-D warnings`; `npm run typecheck` e `npm test` em `apps/desktop/ui`.

## Limites e riscos

**O que a verificação prova.** Só que o comando devolveu o código esperado na árvore de trabalho naquele momento. Não prova que a Task foi feita: o agente pode enfraquecer ou apagar testes. Manter a configuração fora do alcance do agente protege o comando, não os arquivos de teste. A evidência da D-02 é necessária, não suficiente.

**Riscos operacionais**

- **Árvore de trabalho compartilhada.** Até `max_parallel_tasks` Tasks (padrão 2) do mesmo projeto rodam no mesmo `root_path`. Outra Task pode mudar arquivos durante uma verificação, e o resultado reflete um estado misturado. O isolamento por worktree é candidato no TODO; este WP não o mitiga.
- **Claude Code real e o achado do WP-06.** O Claude Code estruturado roda com `--permission-prompts none` e não consegue usar `Edit` nem `Bash`. Com este desenho, essas Tasks gastam um retry e terminam `BLOCKED`. O aceite positivo do WP-07 não depende disso (resposta 12), mas uma execução real em que o agente altera código e passa na verificação continua impossível até o problema de permissões ser resolvido. Isso limita o WP-08.
- **Aprovação remota.** Um cliente MCP OAuth (`Client`) pode aprovar, com os mesmos direitos do usuário. O acesso remoto do MCP não foi auditado (Plan §9): quem expõe o MCP por túnel expõe também a aprovação.
- **Configuração só no boot.** Mudar a verificação exige reiniciar o Cortex. A configuração é local à máquina, chaveada pelo `project_id`.
- **Argumentos restritos.** `" % ! ^ & | < > ( )` são recusados em todo comando. Uma suíte que precise deles vai para um script do projeto.
- **Downgrade.** Um build antigo recusa o `config.json` com a seção `verification` e o `objectives.json` v2, nos dois casos com erro explícito. A volta é tirar a seção e restaurar `objectives.v1.json.bak`, perdendo as Tasks criadas depois da migração.
- **Custo.** No padrão, há um turno extra por Task que falha a verificação (`max_retries = 1`), dentro do teto de 10 execuções da D-09.
- **Throughput.** O Agent fica `BUSY` durante a verificação; suítes longas prendem o Agent e a vaga. O pico de árvores pode passar de `max_active_processes` (R-a).
- **Crash.** Uma morte do Cortex durante a verificação gasta um retry.
- **Redação é melhor esforço.**
  - Os padrões não cobrem todo formato.
  - Um segredo cortado no limite de 8 KiB da linha pode escapar do padrão.
  - O comando pode ler segredos do disco (`USERPROFILE`, `APPDATA`, `.npmrc`) e imprimi-los.

  A garantia real é outra: nenhum segredo do Cortex entra no ambiente (allow-list). O Cortex não é sandbox (D-08).
- **Codificação.** Programas que escrevem na página de código OEM ou ANSI do Windows chegam com caracteres de substituição (UTF-8 com perdas).
- **Tipo de Task.** Toda Task do projeto é verificada, inclusive as que não mudam código. Filtrar por tipo de Task fica fora deste WP.
- **Vaga devolvida antes da hora.** Quando a Session fecha (stop ou crash do Agent) com a verificação ainda morrendo, a vaga volta até 12 s antes do fim da árvore.
- **`stop` sem garantia de árvore vazia.** O Process Manager informa a saída mesmo com a árvore não vazia depois de 2 s (Achado 7). O fallback é parar o Agent e deixar o registro para o boot. O teste de aceite de cancelamento confere também pelo SO.
- **Projetos novos no modo estrito.** Um projeto criado pela janela nasce sem verificação, e todas as suas Tasks pedem aprovação até a configuração existir.

**Achados adjacentes, não corrigidos aqui**

- Os runtimes herdam o ambiente inteiro (Achado 10).
- A saída de agente não tem redação (Achado 11).
- `SystemCommands` roda sem vaga nem owner Session (Achados 8 e 9).
- I8 fala num marcador de owner que o código não tem (Achado 15).
- A documentação de `ProcessHandle::stop` (`ports.rs:386`) promete árvore vazia, e o código não garante isso (Achado 7).
- O registro do WP-06 diz que a interface não cadastra projeto, mas ela cadastra (Achado 15).

**O que tornaria o desenho errado** (rever se acontecer):

- O WP-08 mostrar que o Agent `BUSY` durante a verificação limita o throughput ou prende vagas demais. Saída: liberar o Agent com um owner que não seja Session, o que muda `ProcessOwner`, `ProcessRecord` e o `sweep`.
- A maioria das falhas de verificação no WP-08 não poder ser corrigida pelo agente (permissões, ambiente). Nesse caso o retry automático só gasta, e o padrão passa a `BLOCKED` na hora, por projeto com `max_retries: 0` ou para todos.
- Reiniciar para mudar a verificação atrapalhar o uso. Saída: um comando que releia só a seção `verification`, com a mesma validação.
- Equipes precisarem de configuração compartilhada. Saída: arquivo no repositório com fingerprint aprovado (opção B).
- O `BLOCKED` da S19 (dependentes de uma Task que falhou, worktree perdida) precisar de saídas diferentes. A causa separa os casos, e a aprovação fica restrita a `verification.*`.
- 4 KiB não conterem a parte útil da saída. Saída: arquivo de saída por Execution.

## Respostas do usuário (2026-10-19)

| # | Pergunta | Resposta (resumo) | Efeito neste ADR |
| --- | --- | --- | --- |
| 1 | Local da configuração | Sistema central de configuração, sem segunda fonte, padrões seguros, validação no boot | Seção `verification` no `config.json`, padrão vazio (bloqueia em vez de concluir), `config.invalid` no boot (Decisão 1) |
| 2 | `.cmd` e `.bat` | Só por uma camada explícita de compatibilidade, nunca por shell livre; invocação direta quando possível; `cmd.exe` restrito, argumentos seguros, diretório controlado, sem entrada interpolada | Resolvedor prefere `.exe`; camada `windows_cmd` com `cmd.exe` absoluto, `/d /v:off /s /c`, argumentos restritos no boot (Decisões 1 e 3) |
| 3 | `objectives.json` v2 | Sim, com versão explícita, migração da v1, validação, testes de compatibilidade e dados preservados | Migração v1 → v2 com `.bak` e testes de compatibilidade (Decisão 1, Evidência) |
| 4 | `BLOCKED`, I5, Plan §4.2/§4.3 | Sim; estado distinto para quem não pode prosseguir com segurança; transições definidas; nunca reportado como concluído | Semântica, transições válidas e inválidas, `ObjectiveStatus.BLOCKED` (§2.3); Plan atualizado (§5) |
| 5 | Política de falha | Retries limitados para falhas transitórias, depois falha ou `BLOCKED` pela causa; permanente sem repetição; preservar trabalho; causa raiz | Opção C, com a coluna "Natureza", `not_run` sem retry, trabalho preservado e mensagem de causa raiz (§2.2, §2.3) |
| 6 | Projeto sem verificação | Estrito; aprovação auditável ou critério alternativo definido; separar execução de conclusão verificada | `BLOCKED(verification.not_configured)`; o critério alternativo é o comando do projeto; `evidence` nos DTOs e rótulos na UI (§2.4) |
| 7 | Onde aprovar | Desktop e MCP, mesma autorização e validação; o MCP não contorna; registrar aprovador, decisão, momento e objetivo | `approve_task` e `retry_task` como `Control` pela regra existente; `HumanDecision` persistido e logado (§2.5) |
| 8 | Agent `BUSY` e vaga da Session | Sim; respeitar a contagem de vagas; liberar exatamente uma vez, inclusive em cancelamento e falha | R-a, com a regra de liberação exatamente uma vez e os testes dela (Decisão 3, item 4) |
| 9 | Allow-list | Aceitar só depois de revisar cada variável; allow-list explícita; nada de herdar sem necessidade definida | Tabela revisada: 15 variáveis saem; `ComSpec` e `PATHEXT` fixados; `env_allow` como necessidade explícita (Decisão 4) |
| 10 | `regex` | Só se for usado e a biblioteca padrão não bastar; versão restrita; testes | Não entra; redator com a biblioteca padrão; critério para entrar depois (Decisão 4) |
| 11 | Nota no TODO | Sim, com link e resumo da dependência | Linha no WP-07 de `Planning/TODO.md` apontando para este ADR |
| 12 | Caso positivo | Teste de integração determinístico ou execução controlada, com o comando real e a transição para `COMPLETED`; testar também a falha | Teste determinístico, execução controlada com `npm test` e os casos de falha (Evidência) |

## Implementação (2026-10-20)

O desenho acima foi implementado como está, com os desvios abaixo. Onde o texto e o código divergem, vale o código.

**Desvios**

- **Espera de uma Task `BLOCKED`.** O código é `waiting.blocked`, não `blocked.<causa>`. A causa fica em `task.cause`, como nas outras esperas.
- **`waiting.verification_ending` não existe.** O dispatcher não despacha uma Task enquanto o Verifier ainda tem uma execução dela (`Verifications::runs_for`). A garantia é a mesma, mas a view não explica a espera.
- **Rótulos da UI.** Enquanto a verificação está `PENDING` ou `RUNNING`, a UI mostra "Turn completed — verifying". Uma Task `BLOCKED` mostra a sua causa. Não há rótulo "awaiting approval", nem a exibição do `project_id` com a verificação ativa.
- **Comandos dos testes reais.** No lugar do binário de teste reexecutado, os testes de `crates/cortex-bootstrap/tests/verification.rs` usam comandos do sistema:
  - `hostname`, que passa e exercita `PATH` e `PATHEXT`;
  - `cmd /d /c exit 3`;
  - um `check.cmd` num caminho com espaço, pela camada `windows_cmd`;
  - `cmd /c set CARGO_PKG`, que prova que o ambiente não é herdado;
  - `cmd /c ping` (filho e neto), conferidos pelo SO no cancelamento e no shutdown.
- **Onde ficam os testes.**
  - Os testes de aplicação estão em `orchestration/tests.rs` (`mod verification`), com o `ProcessPort` falso, não em `verification/tests.rs`.
  - O teste da migração v1 → v2 está em `repositories.rs`, não em `tests/objectives_migration.rs`.
  - Os testes da camada `.cmd` estão no módulo `windows_cmd.rs` e no teste real acima, não em `tests/windows_cmd.rs`.

**Não feito** (o plano de testes pedia). Atualizado em 2026-10-21: os itens fechados dizem o teste que os cobre.

- ~~o ponto de morte `busy_verifying` no `kill_recovery.rs`~~. **Fechado** por `killed_while_verifying` (`6340c4e`).
- ~~`npm_test_passing_completes_the_task` (`#[ignore]`, com Node)~~. **Fechado** sem `#[ignore]`, com a variante `npm_test_failing_blocks_the_task` (sessão 04). A repetição real do WP-06 continua não feita: gasta tokens (D-09).
- nos testes de aplicação ou de integração:
  - ~~timeout~~. **Fechado** por `a_verification_that_times_out_ends_its_tree_and_is_retried_then_blocks_never_completing` e `a_tree_that_outlives_the_timeout_stops_the_agent_and_the_task_is_not_run_again` (`48694fa`);
  - ~~crash do runtime durante a verificação (`ABORTED`)~~. **Fechado** por `a_crash_of_the_agent_during_the_verification_aborts_it_and_ends_its_tree` (sessão 04). `ABORTED` é o `VerificationStatus::Aborted` que já existe: a tentativa fica `CRASHED`, a Task volta a `READY`, o Verifier encerra a árvore e o Agent `CRASHED` não é liberado;
  - causa no `DRAINING`. O `CANCELLED` e a árvore encerrada têm teste (`a_shutdown_during_the_verification_cancels_it_and_leaves_no_process`); a causa `agent.stopped` e o `core.stopped`, não;
  - ~~ociosidade depois de uma verificação longa~~. **Fechado** por `a_verification_longer_than_the_idle_limit_keeps_the_agent_busy_and_restarts_its_idle_time` (sessão 04): Agent `BUSY` e Task `RUNNING` além do limite, e o tempo ocioso contado a partir do fim da verificação;
  - ordem dos eventos;
  - hook em `task.blocked`;
  - 10 MiB de saída;
  - avisos de boot (`config.verification_unknown_project` e `config.verification_unresolved`);
  - ~~`approve_task` e `retry_task` pelo MCP de ponta a ponta~~. **Fechado** por `a_blocked_task_is_approved_and_retried_through_the_tools_bound_to_its_attempt` (`crates/cortex-bootstrap/tests/tasks_mcp.rs`, sessão 05): HTTP real, agente recusado, tentativa errada recusada, repetição sem segundo registro.

As três lacunas fechadas na sessão 04 eram só de cobertura: os testes passaram no código de `2cab57b`, sem correção. Cada um falha quando o código que ele protege é removido (mutação temporária, revertida): a renovação da atividade em `SessionRegistry::unbind`, o `verifications.cancel` de `left_busy` e a extensão `cmd` do resolvedor.

**Achado durante a implementação (corrigido).** No Windows, `TcpStream::try_clone` devolve um handle herdável. O servidor MCP guardava esse clone de cada conexão para o shutdown. Assim, todo processo iniciado durante uma chamada (runtime ou verificação) herdava o socket e segurava a conexão aberta até sair; quando saía, a conexão era resetada (10054). O problema já existia, mas a verificação tornou os spawns concorrentes comuns. Agora o servidor compartilha o único socket por `Arc` (`crates/cortex-mcp/src/server.rs`). O teste de regressão é `a_process_started_during_a_request_does_not_hold_its_connection_open` (`crates/cortex-bootstrap/tests/mcp.rs`): ele falha com o clone e passa sem ele.

**Nota DA-1 (2026-10-20): falha de `add_process_ref` na verificação.** O usuário decidiu manter o comportamento: o Verifier registra `verification.not_recorded` e a verificação segue (`crates/cortex-application/src/verification.rs`, `execute`).

- O registro de que fala o Passo (2) e a linha "Uma morte entre o spawn e o registro" é o `ProcessRecord` em `processes.json`. Ele é gravado com o processo suspenso, antes do `resume` (`LocalProcesses::run`). O recovery encerra o processo por identidade a partir dele (`reconcile_orphans`).
- `Attempt.process_refs`, em `objectives.json`, serve à rastreabilidade (UI e MCP). Recovery, cancelamento e sweep não o leem, então a falha ao gravá-lo não enfraquece a proteção.
- Teste: `a_process_ref_that_cannot_be_recorded_is_logged_and_the_verification_goes_on` (`orchestration/tests.rs`). Investigação: `Planning/p4-add-process-ref.md`.

## Fechamento do ciclo de decisão (2026-10-22, sessão 05 da sprint)

O ciclo existia (`approve_task`, `retry_task` e `cancel_task` no desktop e no MCP). Faltavam o vínculo da decisão com a tentativa que a pessoa viu, a idempotência que o MCP já declarava (`idempotent`) e a evidência na tela de quem decide. Decisões do usuário, uma pergunta (2026-10-22): `execution_id` **opcional**; uma linha de detalhe na Task `BLOCKED`; "rejeitar" é o `cancel_task` que já existe, e não ganha ação nova.

**Vínculo e idempotência (Orchestrator, regra única das duas superfícies)**

- `HumanDecision.execution_id` (campo aditivo, `#[serde(default)]`, sem novo `schema_version`): a tentativa cujo bloqueio a decisão resolveu, a última no momento. `null` em decisão gravada antes (`a_decision_stored_before_it_named_its_attempt_still_reads`). Vale para aprovar, tentar de novo e cancelar.
- `approve_task` e `retry_task` ganham `execution_id` opcional (`seen`), em `CortexApi`, no comando Tauri e na ferramenta MCP. Com ele:
  - uma Task cuja última tentativa é outra é recusada com `task.state_conflict` ("has moved on from the attempt"), sem gravar nada: a pessoa não decide sobre um resultado que não leu;
  - repetir uma decisão do mesmo tipo já gravada para essa tentativa devolve a Task como está: nenhum segundo `HumanDecision`, nenhum evento, nenhuma nova tentativa. Vale mesmo que a Task já tenha avançado (um `retry_task` repetido não repete a nova tentativa, nem decide sobre o novo bloqueio).
- Sem `execution_id`, a decisão se aplica à última tentativa e um segundo pedido continua sendo `task.state_conflict`: sem o id não se distingue repetição de engano. A UI sempre o envia (a última tentativa que a linha mostra).
- A autorização não mudou (`Control`; `Agent` e `Hook` recusados). O log `task.human_decision` registra cada pedido, inclusive uma repetição; o registro da Task, não.
- As descrições das duas ferramentas MCP tinham espaços literais no lugar das continuações de linha; foram reescritas junto.

**Evidência na tela (Tasks).** Sob a Task `BLOCKED` (com verificação) ou com decisões, uma linha recolhida: "Verification · npm test exit 1 (expected 0) · 1 decision". Aberta, mostra o comando com o código esperado e o prazo, o resultado e a duração, as caudas de `stderr` e `stdout` (já redigidas pelo Core, dado e não HTML), o que o agente reportou (`candidate_result`) e as decisões (quem, de onde, quando, nota). Os tipos TS de `VerificationDto` não declaravam `spec`, `candidate_result` nem `duration_ms`, e `DecisionDto` não tinha `execution_id`: corrigidos. Nenhum estado visual novo: o estado continua vindo do status e da causa existentes.

**Testes**

- Domínio: `a_decision_names_the_attempt_it_resolved_and_a_stale_or_repeated_one_changes_nothing` (tentativa errada, repetição de retry e de aprovação sem evento, retry repetido depois de um novo bloqueio, Task que nunca foi bloqueada, Task inexistente). Sem o `already_decided` de `approve_task` o teste falha (mutação temporária, revertida).
- Aplicação: `a_decision_repeated_or_aimed_at_another_attempt_is_not_recorded_twice` (cliente MCP e desktop, tentativa de outra Task) e `approving_a_failed_verification_keeps_the_secret_out_of_the_decision_and_the_log` (token na saída da verificação: nem na Task, nem na decisão, nem no log; `[REDACTED]` fica).
- MCP de ponta a ponta, no teste de `tasks_mcp.rs` acima.
- UI: `tasks.test.tsx` (evidência visível, aprovação ligada à tentativa mostrada, recusa de Task que avançou, botões presos enquanto a decisão está em voo) e `tauriClient.test.ts` (argumentos do IPC).
- Os casos de cancelamento, crash do Agent e timeout da verificação já tinham testes (`orchestration/tests.rs`, `tests/verification.rs`) e não foram repetidos.

**Execução real (execução 2 de 10 de D-09; registro em `Planning/wp06-run.md`).** O app real com Claude Code, num clone do sandbox e com `["npm", "test"]` configurado: duas tentativas (uma nova, com a saída da verificação no contexto), as duas `FAILED(verification.failed)`, a Task `BLOCKED`, o agente sem escrever nada (`--permission-prompts none`, como no WP-06). A tela mostrou a linha de evidência, o Approve na tela levou a `COMPLETED` com `human_approval`, uma aprovação de tentativa errada foi recusada e a repetição pelo MCP não gravou segunda decisão. Nenhum turno bem-sucedido concluiu a Task.

**Não verificado / limites**

- A **tentativa de uma Task que o agente de fato corrige** (verificação que passa com o Claude Code real) continua impossível enquanto o problema de permissões do WP-06 não for resolvido: o caso positivo real não foi visto. Só o teste determinístico e `hostname`/`npm` de `tests/verification.rs`.
- O `retry_task` pela tela de uma Task `BLOCKED` real não foi exercitado com modelo (gastaria outro turno); só pelos testes e pelo MCP de teste.
- A causa de uma falha do Node usa a última linha não vazia da saída: no teste real foi `}`, e a linha da Task disse "`npm test` exited with 1 (expected 0): }". A linha de evidência traz o resto; a regra da causa (§2.2) não foi alterada.
- Um clique em Approve decide, sem segunda confirmação. A pessoa pode ver a evidência antes, mas a tela não exige que a abra.

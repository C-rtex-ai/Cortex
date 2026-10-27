# ADR 0027 — Worktrees e leases de paths para Tasks concorrentes

- **Status:** aceito e implementado (sessão 11 da sprint `Planning/sprint-orquestracao/`, decisões do usuário de 2026-10-25; issue Linear WIT-11).
- **Data:** 2026-10-26
- **Contexto:** Tasks concorrentes do mesmo projeto rodavam todas na pasta do projeto. O que existia (passo 1 do prompt):
  - **O turno de uma Task** é um `send` na sessão de runtime do Agent, aberta no start com `RuntimeStartRequest::working_dir` = raiz do projeto. Claude Code e OpenCode têm um processo persistente preso a essa pasta; Codex lança um processo por turno com `--cd <pasta>`.
  - **Nenhum runtime escreve hoje:** Claude Code roda com `--permission-prompts none` (nega Edit e Bash, WP-06), Codex com `--sandbox read-only`, OpenCode recusa os pedidos de permissão. A verificação do projeto (ADR 0020) pode escrever (build, testes). O mecanismo desta sessão vale para quando o Permission System liberar escrita.
  - **Reservas (ADR 0024):** a Execution `RUNNING` é a reserva; `Orchestrator::start_attempt` confere os tetos sob o lock.
  - **Handoff (ADR 0026):** o selador resolvia a raiz pelo projeto e pediu à sessão 11 a raiz do worktree.
  - **Git:** nenhum código do Core chamava git. O `CommandPort` (`SystemCommands`) já roda comandos sem shell, num Job Object, com timeout e saída limitada.
  - **Plan §4.3:** "Worktree registrada e ausente → Task `BLOCKED`", "Lock sem dono vivo → liberar" e a regra de ouro: o recovery só encerra o que prova ser do Cortex.

## Decisões

### 1. Dois opt-ins na Task (decisão do usuário)

- **`paths`** (escopo de escrita): paths do projeto que a Task escreve, com a sintaxe de `outputs` (`check_output_path`, até 8, repetidos contam uma vez). Uma pasta cobre o que tem dentro. Dá o **lease**, em qualquer runtime.
- **`requirements: ["workspace_isolation"]`**: a Task roda cada tentativa num **worktree Git próprio**. `workspace_isolation` entrou em `KNOWN_REQUIREMENTS`, então o roteamento já exclui runtime que não declara a capability (`CapabilityMissing`, `waiting.no_eligible_agent`, cuja mensagem agora cita a capability).
- Task sem os dois roda como antes. Os campos são opcionais e aditivos: `objectives.json` continua schema 3.

### 2. Lease = a Execution `RUNNING` (decisão do usuário)

- **Nada novo é gravado:** como as reservas da ADR 0024, o lease existe enquanto uma Execution da Task roda. `scheduler::lease_holder` acha a Task `RUNNING` do mesmo projeto cujos `paths` sobrepõem os da candidata.
- **Sobreposição** (`workspace::paths_overlap`): parte a parte, sem caixa e ignorando pontos e espaços finais (o Windows os ignora). Dois jeitos de escrever o mesmo arquivo sempre se sobrepõem; uma sobreposição falsa só faz esperar.
- **Adiamento com motivo:** a Task espera com `WaitReason::PathsLeased` (`waiting.paths_leased`, nomeia a Task dona e o path) sem consultar o Router. O scheduler também conta as Tasks que a própria rodada inicia.
- **Aquisição atômica:** `start_attempt` recusa (`Ok(None)`) sob o lock do Orchestrator, na mesma escrita que inicia a tentativa. Rodadas concorrentes nunca iniciam duas Tasks sobrepostas.
- **Liberação em todo fim:** completa, falha, cancelamento, crash, verificação encerrada, e o recovery do boot, que termina toda Execution `RUNNING`.
- **Renovação implícita:** o lease vale enquanto a Execution roda. Sem TTL nem heartbeat; heartbeat e timeout são da sessão 12.

### 3. Turno em outra pasta: capability `workspace_isolation` (decisão do usuário)

- **Contrato:** `RuntimeCapabilities::workspace_isolation` e `RuntimeSession::send_in(input, working_dir)`. O padrão recusa com `runtime.capability_missing`. Entrou sem mudar a versão do contrato, como `skills` e `context_handoff`.
- **Codex declara:** o turno é o mesmo `codex exec` com `--cd <worktree>`, processo iniciado lá, **sem `resume`**. A thread que ele abre nunca substitui a da sessão, então nenhuma conversa vaza de uma pasta para outra.
- **Claude Code e OpenCode não declaram:** processo persistente preso à raiz. Nunca simulado.
- **Suíte de contrato:** `a_turn_runs_in_the_folder_it_is_sent_in` (para quem declara) e `send_in_is_refused_without_the_capability` (para os outros). Os três adaptadores passam.

### 4. Um worktree por Task, com owner persistido

- **Onde:** `<dados>/worktrees/<task_id>`, branch `cortex/<task_id>`, criado do `HEAD` do repositório do projeto. A pasta do projeto precisa ser o topo de um repositório com commit (`workspace.not_a_repository`, `workspace.not_repository_root`, `workspace.no_commit`).
- **Travado:** `git worktree add --lock --reason "cortex task <id> from <base>"`. A trava afasta `git worktree prune` e diz de quem é o worktree.
- **Reusado pelos retries:** a tentativa seguinte continua o trabalho da anterior, como acontecia na pasta do projeto.
- **Owner persistido:** `Orchestrator::record_workspace` grava `Execution.workspace` (`path`, `branch`, `base`) antes do envio do turno. A Execution que rodou num worktree o nomeia.
- **Preparação:** em `Orchestration::instruct`, depois do contexto de handoff e antes de `begin_turn`. Uma falha `workspace.*` termina a tentativa e **bloqueia** a Task (`next_after`: causa com prefixo `workspace.` → `BLOCKED`, não `FAILED`), então os dependentes esperam a pessoa e nada é enviado.

### 5. Identidade provada antes de qualquer ação

- **`GitWorkspaces::prove`** exige que o worktree:
  - seja uma pasta real (não link nem junction) diretamente sob a pasta de worktrees;
  - tenha como nome o id da Task (só `[A-Za-z0-9-]`, validado antes de qualquer git);
  - esteja listado pelo repositório do projeto naquele path, no branch da Task, travado com o motivo da Task;
  - tenha como pasta Git comum a do projeto.
- **Falhou:** `workspace.unowned`, e a pasta fica como está, seja quem for que pediu.
- **Registrado e ausente:** `workspace.lost`. A pessoa roda `git worktree prune` e tenta de novo; o branch guarda o que foi commitado.
- **O registro deve bater:** `integrate` e `remove` recusam um `Workspace` gravado que não aponta para o lugar e o branch da Task.

### 6. Porta e implementação Git

- **Porta:** `WorkspacePort` no domínio (`prepare`, `integrate`, `remove`), com `NoWorkspaces` (recusa) e o fake `FakeWorkspaces`.
- **Implementação:** `GitWorkspaces` em `cortex-infrastructure/src/worktrees.rs` é o único lugar que roda git.
- **Toda chamada passa pelo `CommandPort`** com:
  - `-C <pasta>`, `core.longpaths=true` e `core.hooksPath` apontando para uma pasta que não existe (nenhum hook do repositório roda);
  - `core.fsmonitor=false`, `gc.auto=0` e `maintenance.auto=false`;
  - `GIT_TERMINAL_PROMPT=0` e `LC_ALL=C` (o que é lido nunca depende de tradução);
  - timeout de 30 s para consultas e de 600 s para checkout e merge.
- **Uma operação de cada vez.**

### 7. Verificação e handoff no worktree

- **Verificação:** a do projeto roda no worktree da tentativa (`Run.workspace`).
- **Selagem:** o handoff sela as saídas no worktree da Execution produtora, **antes de qualquer integração** (pergunta da ADR 0026). `FsOutputSealer` aceita como raiz só uma pasta real diretamente sob a pasta de worktrees (`with_worktrees`); qualquer outra é `outside_project`.
- **Consumidor:** confere os artefatos no worktree do produtor enquanto ele não foi integrado (`Incoming::workspace`). O bloco do contexto diz que os artefatos estão relativos àquele worktree, com o caminho absoluto, e que ainda não foram integrados. Depois da integração, confere na pasta do projeto.

### 8. Integração explícita: `integrate_task` (decisão do usuário)

- **Ação de controle** (API `integrate_task_as` + tool MCP `integrate_task`): o desktop e o MCP decidem; Agents e hooks recebem `permission.denied` (`Action::IntegrateTask`).
- **Elegível:** só Task `COMPLETED` cuja Execution vencedora (`result.execution_id`) rodou num worktree, e uma vez só (`Objective::workspace_to_integrate`, conferido de novo sob o lock em `record_integration`).
- **Passos:**
  1. Recusa se o índice do usuário tem algo staged (`workspace.index_not_clean`).
  2. Commita o worktree no **branch da Task** (identidade `Cortex <cortex@localhost>`, sem hooks, sem assinatura).
  3. Confere conflito com o `HEAD` do projeto por `git merge-tree --write-tree` (`workspace.conflict`, nomeia até 5 paths).
  4. Faz `git merge --squash`, que recusa sobrescrever mudança local (`workspace.local_changes`).
- **Resultado:** as mudanças ficam **staged, sem commit no branch do usuário**. Nada é mesclado no branch dele, enviado (push) ou apagado. Toda recusa deixa a pasta do projeto como estava.
- **Registro:** `Task.integration` (`execution_id`, `commit`, `files`, `approver`, `integrated_at`, `note`) e o evento `task.integrated`, que nunca leva path. Depois o worktree, agora limpo, é removido; o branch fica.
- **Remoção:** nunca remove um worktree com algo não integrado (`workspace.dirty`, `git worktree remove` sem `--force`). Uma remoção que falha só gera log (`workspace.not_removed`).

### 9. Recovery

- **Nada é removido:** a pasta de uma Execution, uma pasta que ninguém prova ser de uma Task, tudo fica.
- **O lease é liberado** porque o recovery termina como `CRASHED` toda Execution `RUNNING`.
- **Processo com PID de outro programa** (`start_time` diferente): não é tocado; o registro é descartado (lógica existente).
- **O retry** reabre o mesmo worktree depois de provar a identidade.

### 10. Superfícies

- **MCP:** `create_objective` aceita `paths`. `Task` mostra `paths` e `integration`; cada tentativa mostra `workspace` (`path`, `branch`, `base`). Tool nova `integrate_task`. `docs/reference.md` documenta tudo (o teste de drift exige).
- **UI:** sem mudança; o desktop envia `paths` vazio. Painel na sessão 16.

## Alternativas descartadas

- **Reabrir a sessão do Agent no worktree** a cada Task isolada: funcionaria nos três runtimes, mas muda o ciclo de vida do Agent e perde o contexto da conversa.
- **`paths` implicar worktree:** Claude Code, que não isola, ficaria também sem lease.
- **Lease com TTL e heartbeat agora:** um lease vencido com o dono vivo deixaria dois escritores na pasta compartilhada. Heartbeat é da sessão 12.
- **Lease até a integração:** bloqueia por mais tempo; o aceite pede não escrever ao mesmo tempo, e a integração já recusa conflito.
- **Worktree por Execution:** o retry perderia o trabalho da tentativa anterior e cada Task deixaria N pastas.
- **Merge commit no branch do usuário:** é o auto-merge que o prompt proíbe. O squash deixa tudo staged para a pessoa revisar.
- **Aplicar um patch (`git apply`):** sem a maquinaria de merge para conflito e fim de linha. O squash foi testado com `core.autocrlf`.

## Limites e riscos

- **Só Codex roda Task isolada**, e nenhum runtime escreve hoje (permissões). Claude Code, o runtime de referência, não tem como mudar de pasta por turno.
- **Preparação na thread do dispatcher** (`shortcut:` em `Orchestration::workspace`): um primeiro checkout lento atrasa as outras instruções da rodada.
- **Projeto em subpasta de um repositório** não é suportado (`workspace.not_repository_root`).
- **Dependente de Task isolada:** recebe um worktree do `HEAD` e não vê a saída não integrada; o bloco aponta o caminho absoluto no worktree do produtor.
- **Worktrees de Tasks que falharam, foram canceladas ou não foram integradas** ficam em `<dados>/worktrees` até a pessoa removê-los. Não há ação de descarte nesta sessão.
- **`git add --all` respeita `.gitignore`:** arquivos ignorados (build) não são integrados e somem com o worktree na remoção.
- **Checkout interrompido no meio:** deixa uma pasta que ninguém prova ser do Cortex (`workspace.unowned`, a pessoa decide).
- **O lease compara paths declarados**, não a escrita real. Um agente pode escrever fora da sua pasta por caminho absoluto: o Cortex não é sandbox de sistema operacional (D-08).
- **Entre tentativas não há lease.** Uma Task `BLOCKED` ou `READY` depois de uma falha não segura seus paths: outra Task sobreposta pode rodar nesse intervalo. Numa Task isolada o trabalho dela está no seu worktree; numa Task da pasta do projeto, não.

## Evidência

- **Testes novos.**
  - **Domínio:**
    - `workspace.rs` (4): sobreposição, grafias do Windows, primeiro path sobreposto, branch.
    - `task.rs` (1): `paths` validados como `outputs`, 9 formas maliciosas, limite, requisito de isolamento.
    - `execution.rs` (1): workspace gravado uma vez, só em execução, ida e volta do JSON.
    - `runtime.rs`: nome declarado da capability.
    - `scheduler/tests.rs` (4): espera com motivo, mesma rodada sem caixa, todo fim libera o lease, 8 inícios concorrentes levam o lease uma vez.
    - `orchestrator.rs` (3): workspace gravado e selagem no worktree, falha `workspace.*` → `BLOCKED` sem cascata, integração só da tentativa vencedora e uma vez, com evento.
    - Suíte de contrato: 2 checagens.
  - **Infraestrutura (`worktrees.rs`, 10, git real em repositório temporário):**
    - isolamento entre Tasks e a pasta do projeto, e reuso no retry;
    - id malicioso recusado antes do git;
    - pasta comum, worktree em outro branch e worktree travado como de outra Task deixados intactos (`unowned` em `prepare` e em `remove`);
    - link no lugar do worktree nunca seguido;
    - worktree registrado e ausente → `lost` até `prune`;
    - raiz que não é topo, repositório sem commit, pasta sem repositório;
    - integração staged sem commit, sem mexer no arquivo do usuário nem nos ignorados, com remoção que mantém o branch;
    - recusas sem mudança (staged, mudança local, conflito);
    - worktree sujo nunca removido;
    - motivo de trava.
  - **Infraestrutura (`artifacts.rs`, 1):** selagem e conferência no worktree; raízes que não são worktree recusadas, inclusive link entre os worktrees.
  - **Application (`orchestration/tests.rs`, 7):**
    - turno, verificação e owner no worktree, e integração só por pessoa;
    - Task isolada nunca vai para runtime sem a capability;
    - espera por lease até o fim;
    - 8 rodadas concorrentes nunca rodam duas Tasks sobrepostas;
    - processo do turno morto → lease liberado e retry no mesmo worktree;
    - falha de preparação → `BLOCKED` sem envio, e retry por pessoa;
    - dependente confere artefatos no worktree.
  - **Codex (1):** turno em worktree com `--cd`, sem `resume`, sem trocar a thread da sessão.
  - **Bootstrap (`tests/worktrees.rs`, 2, composição real e git real):**
    - duas Tasks isoladas escrevendo ao mesmo tempo, cada uma no seu worktree, nada chegando à pasta do projeto; integração de uma (staged, `HEAD` intacto, worktree removido, branch mantido); recusa da outra por índice staged e depois por conflito, sem mudança;
    - crash com Task isolada em execução e registro de processo cujo PID é deste teste (outro programa): o recovery não mata o processo (`orphans_terminated` 0, registro descartado), mantém o worktree com o trabalho e uma pasta estranha, libera o lease (Task sobreposta roda) e o retry continua no mesmo worktree.
- **Mutação.** Sem a guarda de lease em `start_attempt`, `every_end_of_the_holders_attempt_releases_its_lease` e `concurrent_starts_of_tasks_writing_the_same_paths_take_the_lease_once` falham (8 inícios passam).
- **Resultados (2026-10-27).**
  - `cargo test --workspace --exclude cortex-bootstrap --no-fail-fast`: tudo passou. domain 351, application 275, infrastructure 168 + 2 + 32, mcp 69, desktop 51 + 1, adapters Claude Code 48, Codex 56, OpenCode 73.
  - `cargo test -p cortex-bootstrap` com todos os binários menos `codex` (antivírus): tudo passou. `mcp.rs` mudou de expectativa por causa desta sessão: a lista fixa de tools ganhou `integrate_task`. `worktrees.rs` (novo) 2.
  - `cargo clippy --workspace --all-targets -- -D warnings`: limpo.
  - `rustfmt --check` nos arquivos tocados: limpo, menos 5 linhas antigas de `cortex-runtime-codex/src/tests.rs` e 2 de `cortex-application/src/lib.rs`, que já estavam assim e não foram mexidas.
  - `git diff --check`: limpo.
- **Não feito.** Nenhuma execução com modelo real (D-09): o Codex não está na lista autorizada, e o turno em outra pasta é a mesma chamada com `--cd`, já verificada contra o CLI (ADR 0009). O teste com o binário real do Codex (`tests/codex.rs`) não roda nesta máquina por causa do antivírus.

## Handoff

Próxima sessão (12): supervisionar timeout, retry e heartbeats sobre execuções isoladas. Pontos de partida:

- **Lease:** é a Execution `RUNNING`, sem TTL. Um heartbeat pode virar renovação explícita.
- **Preparação do worktree:** roda na thread do dispatcher. Um timeout ou um worker para o checkout cabem no supervisor.
- **Falhas `workspace.*`:** já bloqueiam a Task para uma pessoa.

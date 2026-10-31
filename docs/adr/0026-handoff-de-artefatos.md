# ADR 0026 — Contexto e handoff de artefatos entre Tasks

- **Status:** aceito e implementado (sessão 10 da sprint `Planning/sprint-orquestracao/`, decisões do usuário de 2026-10-24; issue Linear WIT-7).
- **Data:** 2026-10-24
- **Contexto:** uma Task dependente precisava receber o que as Tasks de que depende produziram, sem copiar estado e sem despejar histórico no prompt. O que existia (passo 1 do prompt):
  - **`Objective::instruction_for`** colava o `result.text` de cada dependência no input da Task. Sem origem (qual Execution?), sem teto agregado (até 9 dependências × o texto de cada uma), sem artefatos e sem checagem de que o texto veio da tentativa que completou a dependência.
  - **`TaskResult`** guarda `execution_id`, `text`, `truncated` e a `evidence` (ADR 0020). `execution_id` é a tentativa que completou a Task: é por ele que o consumidor acha o resultado certo, nunca pela "última tentativa".
  - **Execution** (ADR 0022) é terminal e imutável. Uma tentativa nova é outra Execution, com outro id.
  - **Mensagens** (ADR 0025) são conversa entre agentes. O handoff da ADR 0025 já dizia que o resultado de uma Task para as dependentes sai do resultado tipado da Execution, e não de mensagens.
  - **Contrato de runtime:** `RuntimeSession::send(&input)` recebe texto. Capabilities são declaradas pelo adaptador; `requirements` e `missing_capabilities` já excluem do roteamento o Agent cujo runtime não declara o que a Task exige (`CapabilityMissing`).
  - **Armazenamento:** `objectives.json` (schema 3) guarda Tasks e Executions. `OutputSealer` é novo: nada no Core lia arquivos do projeto para o Orchestrator.
  - **Fora deste ADR:** isolar alterações concorrentes com worktrees e leases (sessão 11). O selador recebe a raiz do projeto de um repositório; a sessão 11 pode dar a ele a raiz do worktree.

## Decisões

### 1. Envelope tipado `Handoff` (`cortex-domain/src/handoff.rs`)

- **Campos:** `version` (1), `source` (`execution_id`, `task_id`, `objective_id`, `project_id`, `attempt_number`), `published_at` e `outcome`.
- **`outcome`** é um enum marcado por `status`:
  - `completed` → `Delivery`: `summary` (primeira linha do resultado, até 240 caracteres), `result` (até 4 KiB), `truncated`, `artifacts` (`path`, `bytes`, `sha256`), `refused` (`path`, `reason`) e `evidence` (a mesma `Evidence` da ADR 0020: verificação que passou ou aprovação de uma pessoa).
  - `failed`, `crashed`, `cancelled` → só `cause`. **Não há campo de resultado nessas variantes**, então falha e cancelamento não têm como virar um resultado de sucesso.
- **Falha e cancelamento são derivados, não gravados.** `Objective::handoff_of(execution_id)` monta o envelope de uma Execution que terminou mal a partir do estado e da causa que ela já guarda. Nenhum caminho de escrita novo.

### 2. Quem autoriza os paths: a Task produtora (decisão do usuário)

- **`outputs`** é um campo opcional da Task (`TaskDraft`, MCP `create_objective`): paths relativos à pasta do projeto, até 8, separados por `/`. O planner não os declara.
- **Sintaxe** (`check_output_path`, usada na criação e de novo ao selar): não vazio, até 200 caracteres, sem controle, sem `\`, sem `:` (drive e streams do Windows), sem `/` inicial, sem partes vazias, `.` ou `..`. Repetidos contam uma vez, na ordem dada. Violou: `validation.invalid_objective`.
- O agente nunca autoriza o próprio path: ele só produz arquivos. O que o Cortex sela é o que a Task declarou.

### 3. Publicação: na mesma escrita que completa a Task (decisão do usuário)

- **Onde:** `Orchestrator::finish_verification` (verificação passou) e `approve_task` (uma pessoa aprovou). Os dois são os únicos caminhos que põem `TaskResult` com evidência, então são os únicos que publicam.
- **Atômico.** O envelope é gravado em `Execution.handoff` no mesmo `objectives.update` que completa a Task e libera as dependentes (`promote_ready`). Uma dependente nunca fica `READY` sem o handoff do predecessor.
- **Depois do fim terminal da Execution e da verificação aplicável.** Uma Execution `COMPLETED` cuja Task ficou `BLOCKED` (projeto sem verificação) não tem handoff até alguém aprovar. Uma tentativa cuja verificação falhou termina `FAILED` e nunca publica sucesso.
- **Uma vez.** `Execution::publish_handoff` só aceita uma Execution `COMPLETED` sem handoff. É a única escrita que uma Execution terminal ainda recebe.
- **Selagem.** Para cada `output` declarado, o `OutputSealer` devolve um artefato (existe, é arquivo regular, dentro do projeto, até 4 MiB) ou uma recusa com motivo (`invalid`, `outside_project`, `missing`, `not_a_file`, `too_large`, `unreadable`). Uma recusa não impede a Task de completar: o handoff a lista em `refused` e o consumidor é avisado. Quem decide se a Task está pronta continua sendo a verificação do projeto.
- **Fato:** `handoff.published`, logo depois de `task.completed` e antes dos `task.ready`. O payload conta artefatos e recusas e nunca leva path nem digest.
- **Sem mudança de schema.** `Execution.handoff` e `Task.outputs` são campos opcionais aditivos (como `routing`): `objectives.json` continua schema 3, e um registro anterior à S10 lê sem eles.

### 4. Preparação do contexto da Task consumidora

`Orchestration::instruct` chama `Objective::incoming_handoffs` e `render_context`:

- **Só predecessores declarados**, na ordem de `depends_on`. Para cada um, o handoff da Execution que completou a dependência (`result.execution_id`). Ele só é aceito se `version` é 1, `source` bate com a Execution, a Task, o Objective e o projeto, a Execution está `COMPLETED` e o `outcome` é `completed`. Senão a dependência entra como "sem handoff entregue" com o motivo (`mismatch`, `unknown_version`, `not_published`, `not_completed`), nunca com o texto de outra fonte.
- **Retry não reaproveita tentativa obsoleta.** A tentativa 1 que falhou na verificação terminou `FAILED` e só tem handoff derivado de falha. A tentativa 2 que passou é a única com envelope de sucesso, e é a que `result.execution_id` aponta. Não existe caminho para o consumidor ler outra.
- **Artefatos conferidos agora.** Cada artefato do handoff é conferido contra o disco pelo selador no momento do despacho: `intact`, `changed` (tamanho ou SHA-256 diferente) ou `unavailable (motivo)`. O texto do contexto diz isso, com o digest selado. Um artefato `changed` ou `unavailable` aparece como tal, nunca como entregue.
- **Tamanho limitado, em qualquer fan-in.** O bloco inteiro tem no máximo 16 KiB. Cada handoff recebe uma parcela igual para o resultado; se mesmo assim não cabe, os últimos handoffs saem e o bloco diz quantos ("N more handoffs left out"). Linhas de resultado são citadas com `| ` e o cabeçalho diz que são dados de outro agente, não instruções.
- **Não mistura projetos.** O selador resolve a raiz pelo `project_id` do Objective. Um artefato de um projeto não é achado na raiz de outro (teste).
- **Observável.** Um registro `orchestrator.context_prepared` (nível `Info`, ou `Warn` se algo foi alterado, indisponível, não entregue ou omitido) com as contagens e a Execution consumidora.

### 5. Transmissão e capability (decisão do usuário)

- **Contrato existente.** O bloco entra no input do turno, que os três adaptadores já repassam como texto. Nenhum canal novo e nenhum texto global invisível: cada Task recebe o bloco que a sua própria Execution montou.
- **Capability `context_handoff`**, declarada pelos três adaptadores (Claude Code, Codex, OpenCode) e pelos fakes de turno. Padrão `false`: um adaptador novo não a afirma por acidente.
- **Exigência implícita.** `Candidate::missing_capabilities` passa a incluir `context_handoff` para toda Task com dependências. Um Agent cujo runtime não a declara é excluído do roteamento com o motivo já existente (`CapabilityMissing: runtime X does not declare context_handoff`), e a Task fica `READY` com `waiting.no_eligible_agent`, cuja mensagem agora cita a capability.
- **Reforço em `instruct`.** Se mesmo assim a Task chegasse a um runtime sem a capability (registro mudou entre a decisão e o envio), a tentativa termina `FAILED` com `handoff.unsupported` (categoria `User`, fatal), em vez de seguir sem contexto.

### 6. Superfícies

- **MCP.** `create_objective` aceita `outputs` por Task. `Task` mostra `outputs`; cada tentativa mostra `handoff` (o envelope publicado, `null` até a Task ser aprovada). `docs/reference.md` documenta os dois.
- **UI.** Sem mudança: a janela não declara `outputs` (a conversão da UI para `CreateTaskRequest` manda a lista vazia) e não mostra handoffs.

## Alternativas descartadas

- **O agente informa os paths na resposta final.** Ele passaria a autorizar o próprio artefato.
- **Arquivo `handoffs.json` separado.** Duas escritas que podem divergir da Execution e um reparo a mais; o envelope dentro da Execution herda a atomicidade e a versão por construção.
- **Falhar só no despacho, sem exigência no roteamento.** Gastaria uma tentativa e uma reserva para descobrir o que a capability já diz antes.
- **Conteúdo dos artefatos dentro do prompt.** Despejaria arquivos no contexto. O consumidor recebe path, tamanho e digest e lê o arquivo do projeto com as próprias ferramentas.
- **Resumo gerado por modelo.** O resumo é a primeira linha do resultado: determinístico, sem chamada nem custo.
- **Digest do envelope inteiro.** Quem edita `objectives.json` edita o digest junto; a defesa útil é conferir a origem contra a Execution e os artefatos contra o disco.

## Limites e riscos

- **Corrida entre a conferência e a leitura.** Um arquivo pode ser trocado entre a checagem do caminho e a abertura (`shortcut` documentado em `artifacts.rs`). O digest vem do que foi lido, então a troca aparece como `changed` na conferência seguinte. Para um agente não confiável com acesso à pasta, a evolução é abrir por handle (`openat`).
- **Links nunca são seguidos**, nem os que ficam dentro do projeto: um output atravessando um link é recusado como `outside_project`. Um projeto que organiza saídas por links precisa declarar o caminho real.
- **Selagem sob o lock do Orchestrator.** Até 8 arquivos de até 4 MiB (32 MiB no pior caso) são lidos e hasheados dentro da escrita que completa a Task. É o preço de publicar de forma atômica; só Tasks que declaram `outputs` pagam.
- **Tasks anteriores à S10** que já estavam `COMPLETED` não têm handoff: o consumidor as vê como "no handoff was published for it". Não há migração.
- **Aprovação por pessoa sela o disco de agora.** Entre o fim da tentativa e a aprovação outro processo pode ter mexido nos arquivos; o handoff reflete o disco no momento da aprovação.
- **Redaction.** O resultado vem do agente e pode ter segredo; ele já passa pelo limite de 4 KiB da sessão, mas o handoff não o redige de novo (ADR 0020, decisão 4). O texto fica citado como dado não confiável.
- **Sem UI** para declarar `outputs` nem para ver o handoff (sessão 16).

## Evidência

- **Testes novos.**
  - Domínio (`handoff/tests.rs`, 14): sintaxe de path (5 válidos e 16 maliciosos), resumo e corte em fronteira de caractere, origem e estado de cada artefato no texto, resultado citado como dado, parcela por handoff, teto de 16 KiB com 8 handoffs de 4 KiB, dependência sem handoff, handoff de falha nunca renderizado como resultado, ida e volta do JSON.
  - Domínio (`task.rs`, 1 e `orchestrator.rs`, 8): `outputs` validado, deduplicado e em ordem; publicação atômica com selagem e evento sem paths; sem `outputs` o selador nem é chamado; aprovação por pessoa publica com a evidência certa e não antes; falha e cancelamento sem resultado; retry entrega só a tentativa aprovada; handoff adulterado (outra execução, projeto, Objective, Task, status, versão, ausente) não é entregue; fan-in em ordem declarada.
  - Infraestrutura (`artifacts.rs`, 9): selagem com tamanho e SHA-256, resposta por output, path malicioso (9 formas, mais 16 na sintaxe do domínio) recusado sem tocar no disco, link/junction para fora e para dentro, limite de 4 MiB (acima, no limite e abaixo), artefato intacto/alterado/ausente, caminho forjado na conferência, projetos que não se enxergam.
  - Application (`orchestration/tests.rs`, 4): fan-in com handoffs na ordem das dependências e artefato ausente; artefato indisponível chega como tal e gera aviso; dependente de Task falha nunca roda; runtime sem a capability nunca recebe dependente e a espera diz por quê.
  - Bootstrap (`tasks_mcp.rs`, 1): ponta a ponta no disco real pelas tools MCP, com `outputs` aceitos e recusados, selagem, e o dependente recebendo o digest conferido.
- **Mutação.** Com a checagem de projeto do `source` desligada, o teste de handoff adulterado falha na asserção "another project".
- **Resultados (2026-10-24).**
  - `cargo test --workspace --exclude cortex-bootstrap --no-fail-fast`: tudo passou. domain 338, application 268, infrastructure 157 + 2 + 32, mcp 69, desktop 51 + 1, adapters 48 / 55 / 73.
  - `cargo test -p cortex-bootstrap` com todos os binários menos `codex` (antivírus): tudo passou. Dois testes mudaram de expectativa por causa desta sessão (`mcp.rs` lista a capability nova; `orchestration.rs` e `tasks_mcp.rs` esperam o bloco novo no input).
  - `cargo clippy --workspace --all-targets`: limpo. `rustfmt --check` nos arquivos tocados: limpo.
- **Não feito.** Nenhuma execução com modelo real (D-09): o handoff não depende de runtime além de `send`. Não há teste da guarda `handoff.unsupported` em `instruct`, só da exclusão no roteamento: o registro de runtimes dos testes é fixo e a guarda só dispara se ele mudar depois da decisão.

## Handoff

Próxima sessão (11): isolar alterações concorrentes com worktrees e leases. O `OutputSealer` já resolve a raiz pelo projeto; um worktree por Execution exige dar ao selador a raiz do worktree da Execution produtora (e ao consumidor, a do seu), e decidir se o handoff sela o worktree antes ou depois de integrar as alterações.

# ADR 0029 — Roteamento por requisito, capacidade e carga

- **Status:** aceito e implementado (sessão 13 da sprint `Planning/sprint-orquestracao/`, 2026-10-28; issue Linear WIT-13).
- **Data:** 2026-10-28
- **Contexto:** o Router da ADR 0018 já filtrava antes de ordenar (modo manual, modo estruturado, runtime registrado e saudável, capabilities, regras `allow`/`deny`, Agent `READY` e livre, tomado no round, runtime no teto) e registrava cada exclusão com código estável na Execution. A sessão 13 pede: requisitos explícitos, desconhecido não é suportado, elegibilidade antes de afinidade, carga e fairness, decisão determinística com motivo de escolha e de exclusão, revalidação entre a decisão e o claim e nenhuma troca silenciosa de runtime. O que faltava, achado na leitura do código (passo 1 do prompt):
  - **Empate:** decidido sempre pela ordem de criação. O primeiro Agent criado recebia toda Task empatada, e os outros esperavam ociosos.
  - **Carga dentro do round:** a carga contava só Agents `BUSY` do snapshot. Um Agent tomado por outra Task no mesmo round ainda era `READY` ali, então duas Tasks do mesmo round iam para o mesmo runtime mesmo com outro runtime vazio.
  - **Motivo da escolha:** só texto livre em `reasons`; as exclusões tinham código, a escolha não.
  - **Runtime per-turn indisponível:** a saúde só excluía Agents parados, porque "uma Session viva prova que o runtime roda". Isso vale para um runtime persistente (o processo continua vivo). Um runtime per-turn (Codex) não tem processo entre turnos, e um check falho depois da partida dizia, sem efeito, que o próximo turno não ia iniciar.
  - **Revalidação no claim:** o claim só conferia `READY` (Agent Manager) e sessão livre (`bind_execution`). A saúde e as regras não eram relidas.
  - **Explicação de uma Task que espera:** a Task mostrava um código `waiting.*` e uma frase, sem as exclusões por Agent que levaram a ela.

## Decisões

### 1. Requisitos explícitos; desconhecido é ausente

- **Vocabulário.** `KNOWN_REQUIREMENTS` passa a incluir `heartbeat` (ADR 0028): uma Task pode exigir um runtime cuja vida o supervisor consegue vigiar. Um nome fora do vocabulário continua recusado na criação (`validation.invalid_objective`), e o schema MCP de `create_objective` agora lista os nomes válidos como `enum`.
- **Compatibilidade por nome.** O que a Task exige é `turn_completion`, seus `requirements` e, com dependências, `context_handoff`. Cada nome que o runtime não declara em `capabilities().declared()` está faltando. Um runtime que não declara nada não suporta nada, e um Agent de runtime não registrado é `routing.runtime_missing`.
- **Interação:** a Task exige o modo estruturado (`routing.terminal_mode`, como antes).
- **Limite de contexto e de recursos:** fora do modelo. Nenhum adapter declara janela de contexto nem custo, então não há o que comparar. Declarar seria inventar compatibilidade.
- **Exclusão consultável.** `Exclusion.missing` lista, na ordem da Task, as capabilities que faltam (`routing.capability_missing`). É opcional no JSON: decisões antigas continuam lidas.

### 2. Ordem: elegibilidade, afinidade, carga, fairness

A chave de ordenação (`Key` em `routing.rs`) compara, nesta ordem:

1. Depois de uma tentativa falha: Agents ainda não tentados, e entre eles os fallbacks configurados do runtime que falhou (ADR 0018).
2. Afinidade: no modo `policy`, a primeira regra `prefer` que casa; nos dois modos, o runtime que o behavior prefere para o tipo da Task.
3. Carga: o runtime com menos Agents trabalhando. Conta `BUSY`, `READY` num turno manual e os tomados neste round.
4. Fairness: o Agent cuja última tentativa (de qualquer Task) começou há mais tempo. Quem nunca rodou uma vai primeiro. Vem de `Execution.started_at` gravados (`last_started` em `scheduler.rs`), nunca do relógio.
5. A ordem de criação.

- **O modo `policy` também usa carga e fairness** como desempate depois das regras. Antes ele caía direto na ordem de criação. As regras continuam decidindo primeiro.
- **Determinístico.** As mesmas entradas dão a mesma decisão. Nada é aleatório e nada lê o relógio.
- **Manual** continua sendo só o Agent atribuído.

### 3. Motivo estável da escolha (`SelectionCode`)

`Route.selected_by` guarda o critério que pôs o escolhido à frente do próximo elegível: o primeiro campo das chaves que difere. Os códigos são:

- `routing.assigned` (manual);
- `routing.only_eligible`;
- `routing.untried_after_failure` e `routing.fallback_after_failure`;
- `routing.preferred_by_rule` e `routing.preferred_runtime`;
- `routing.least_loaded` e `routing.least_recently_used`;
- `routing.creation_order`.

O código também fecha a frase de `reasons` (`[routing.least_loaded]`). O campo é opcional no JSON: `objectives.json` continua schema 3, e uma decisão gravada antes lê `selected_by: null`.

### 4. Runtime per-turn com check falho depois da última mudança do Agent

`candidate()` (aplicação) marca `runtime_unavailable` de um Agent `READY` ou `BUSY` de runtime per-turn quando o último check falhou depois de `Agent.updated_at` (a última mudança de estado do Agent). Um check mais antigo que a partida ou que o último turno fica superado por essa evidência, como antes. Um runtime persistente segue a regra antiga: o processo vivo prova que ele roda.

A Task espera com `waiting.not_routable` e a exclusão `routing.runtime_unavailable`. O check que volta a passar publica `runtime.health_changed`, que já acordava o dispatcher, e a Task é despachada.

### 5. Revalidação entre a decisão e o claim; sem fallback silencioso

- **Dentro do lock do Agent Manager.** No `request_busy` do claim, antes de `bind_execution` e de qualquer escrita, o Agent é relido (`candidate()` com o Agent atual, a sessão e o quadro de saúde) e passa de novo pelos filtros duros de `decide` (`routing::recheck`). Ficam de fora os dois filtros do round (tomado no round, runtime no teto), que o round e o `Orchestrator::start_attempt` já aplicam.
- **Se falhar:** o claim é recusado com `routing.candidate_stale` (categoria `User`, uma corrida perdida como as outras). Nada é reservado: o Agent continua `READY`, a sessão sem vínculo e a Task `READY` sem Execution. O log `orchestrator.dispatch_skipped` leva o código e a mensagem, com o código da exclusão (por exemplo `routing.runtime_unavailable`).
- **Sem troca no mesmo round.** O claim nunca passa para um fallback da rota antiga. A mudança que tornou o candidato obsoleto acorda o dispatcher (evento de saúde, de Agent ou de Task), e o round seguinte decide de novo, com uma decisão nova gravada na Execution que ela iniciar.

### 6. Explicação exposta às superfícies

- **Task que espera:** o scheduler guarda a rota no `TaskDecision.route` de um `Wait` decidido pelo Router. `Waiting.excluded` leva as exclusões (agente, runtime, código, mensagem, regra, `missing`).
  - **MCP:** `waiting.excluded` em `get_task_status` e `list_tasks`.
  - **Desktop:** `WaitingDto.excluded`. A tela Tasks mostra "Router excluded N agent(s)" sob a Task, com a lista atrás de um disclosure.
- **Tentativa despachada:**
  - **MCP:** `routing.selected_by` e `excluded[].missing` (serialização direta do domínio).
  - **Desktop:** `RoutingDecisionDto.selected_by` e `RoutingExclusionDto.missing`. O disclosure da decisão mostra "Selected by" com o código.

## Alternativas descartadas

- **Contador de geração por Agent para detectar decisão obsoleta.** O lock do Agent Manager já serializa o claim. Reler o Agent ali e repetir os filtros é mais simples e cobre também saúde e regras, que um contador de estado do Agent não veria.
- **Tentar o próximo fallback da rota quando o claim falha.** É exatamente o fallback silencioso que o prompt proíbe, e a rota foi decidida sobre um snapshot que já se mostrou velho.
- **Fairness por número de tentativas ou por tempo ocioso medido agora.** Contagem acumulada favorece Agents novos para sempre, e tempo medido agora depende do relógio, o que quebra o determinismo. O instante gravado da última tentativa não tem nenhum desses problemas.
- **Excluir todo Agent de runtime com check falho, inclusive persistente.** Regrediria a ADR 0018: um processo vivo prova mais que um check de executável.

## Limites e riscos

- **Health só é rechecado** no boot, ao listar runtimes (mais velho que 60 s) e quando forçado. Um runtime per-turn excluído volta quando alguém lista os runtimes, ou num boot. A Task diz por que espera e o que fazer.
- **Fairness olha só tentativas de Tasks.** Turnos manuais do usuário não contam como uso. Eles contam como carga enquanto rodam.
- **A carga é por runtime**, não por Agent: um Agent elegível está sempre livre, então a carga dele é sempre zero.
- **Sem limite de contexto ou de custo** (seção 1).

## Evidência

- **Testes novos.**
  - **Domínio (`routing/tests.rs`, 6):**
    - capability não declarada falta por nome, e quem não declara nada não suporta nada;
    - empate pelo uso mais antigo e depois pela ordem de criação, também no modo `policy`, determinístico;
    - carga conta tomados no round e Agents `READY` em turno;
    - o código de escolha nomeia o critério decisivo (preferência, regra, manual, retry, fallback, nenhum);
    - `recheck` recusa candidato que perdeu elegibilidade (saúde, turno, parado, terminal, regra) e ignora o round;
    - decisão gravada sem `selected_by` ainda é lida.
  - **Domínio (`scheduler/tests.rs`, 3):** um round espalha Tasks entre runtimes pela carga; entre rounds, quem rodou há mais tempo vai primeiro; Task sem Agent possível espera com todas as exclusões do Router, e um despacho não duplica a rota.
  - **Aplicação (`orchestration/tests.rs`, 2):**
    - runtime per-turn com check falho depois da partida não recebe Task, que espera expondo a exclusão; quando o check volta a passar, ela é despachada e completa;
    - Agent que deixou de ser elegível entre a decisão e o claim não é reservado (Agent `READY`, sessão sem vínculo, nenhuma Execution, log `routing.candidate_stale` + `routing.runtime_unavailable`), e o round seguinte decide de novo.
  - **UI (`tasks.test.tsx`, 1 novo e 1 estendido):** "Selected by" com o código no disclosure da decisão; a lista "Router excluded" de uma Task que espera, com código e Agent, só onde há exclusões.
- **Teste ajustado.** `a_fan_out_runs_in_parallel_and_the_fan_in_waits_for_every_branch`: depois de `a1` rodar `a`, o ramo `b` vai agora para `a2`, que nunca rodou (fairness). Antes ia para `a1` pela ordem de criação.
- **Mutação.** Duas, restauradas em seguida:
  - sem o `recheck` no claim, o teste da corrida falha;
  - sem a regra per-turn em `candidate()`, o teste do runtime per-turn falha.
- **Contratos ajustados.** Os testes do host desktop que fixam o JSON (`a_routing_decision_serializes_as_the_tasks_screen_reads_it`, `an_objective_is_created_listed_and_cancelled_as_the_dto_contract`) passaram a esperar `selected_by` (`null` numa decisão antiga), `missing` e `waiting.excluded`. `docs/reference.md` documenta os códigos `routing.*`, `waiting.excluded`, `waiting.not_routable` (antes ausente da lista), o campo `routing` da tentativa (antes não documentado) e `heartbeat` nos requisitos.
- **Resultados (2026-10-28).**
  - `cargo test` por crate, `--no-fail-fast`: domain 373 (364 antes), application 288 (286), infrastructure 169 + 2 + 32, mcp 69, desktop 51 + 1, adapters Claude Code 48, Codex 56, OpenCode 73. Tudo passou.
  - `cargo test -p cortex-bootstrap --lib` com os 18 binários de integração menos `codex` (antivírus): tudo passou.
  - UI: `vitest run` 28 arquivos, 504 testes; `tsc --noEmit` limpo.
  - `cargo clippy --workspace --all-targets -- -D warnings`: limpo.
  - `rustfmt` nos arquivos tocados: limpo, menos as 2 linhas antigas de `cortex-application/src/lib.rs` (a ordem de `MAX_OUTPUTS_PER_TASK`), que já estavam assim.
  - `git diff --check`: limpo.
- **Não feito.** Nenhuma execução com modelo real: o roteamento é exercitado com os runtimes fake, e o Claude Code desta máquina estava deslogado (`claude auth status`: `loggedIn: false`).

## Handoff

Próxima sessão (14): proposta de decomposição revisável para novos Objectives. O que esta deixa pronto:

- **`TaskDecision.route`** traz, para cada Task que esperaria, as exclusões do Router. Uma proposta pode mostrar antes da criação quais Agents rodariam cada Task e por que não, chamando `schedule` sobre o rascunho.
- **`KNOWN_REQUIREMENTS`** é o vocabulário que um planner pode propor por Task, agora com `heartbeat`.

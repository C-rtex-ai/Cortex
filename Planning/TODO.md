# Cortex — TODO / Especificação Operacional

> Este arquivo é a fonte operacional principal para o Claude Code implementar o Cortex. O `Plan.md` é a fonte da **arquitetura** (o quê e por quê); este TODO é a fonte do **trabalho** (o que fazer agora, em que ordem, como provar que terminou).
> Cada sessão é uma missão fechada. Não tratar os itens como sugestões.
> O agente deve ler esta sessão, as seções do `Plan.md` citadas nela e o estado real do repositório antes de editar qualquer código.
> Em conflito: **Plan** vence em *como* (fronteiras, estados, invariantes); **TODO** vence em *o quê/quando* (escopo da sessão). Código existente e funcional é inspecionado primeiro (Plan §64.2).

## Como usar este arquivo

1. Trabalhar uma sessão por vez, na ordem do **mapa de dependências** (abaixo) — não necessariamente na ordem numérica. Sessões marcadas como paralelas só podem rodar juntas se não tocarem os mesmos módulos.
2. Antes de codificar, executar o **Protocolo de abertura** (abaixo).
3. Implementar as **Tarefas** da sessão, na ordem. Cada tarefa de comportamento nasce com o seu teste (linha `Teste:`); não existe etapa final de "testar tudo".
4. Uma sessão só termina quando **todos** os itens de *Critérios de conclusão* e o *Encerramento comum* forem verdadeiros. Marcar `[x]` no título só então.
5. Não implementar o que está em *Fora do escopo*, nem conceitos de sessões futuras "para adiantar". Anotar a ideia e seguir.
6. Reutilizar abstrações existentes; não duplicar mecanismos. Uma sessão posterior **evolui** o que a anterior criou, nunca cria um segundo mecanismo.
7. Não reescrever o projeto para acomodar uma feature localizada; refatorar só o necessário para manter contratos coerentes.
8. Preferir lógica determinística para scheduler, filas, estados, locks, limites, retries, persistência, permissões e recovery. **LLM aconselha; o Cortex Core decide e executa.** LLM só em classificação ambígua, planejamento ou síntese, com saída validada.
9. Um Agent cadastrado não implica um Process ativo. Nenhum processo extra gratuito.
10. Todo processo externo tem lifecycle, owner e forma segura de encerramento conhecidos.
11. Todo estado que precisa sobreviver a reinício tem persistência explícita.
12. Erros recuperáveis têm estratégia de recuperação ou mensagem operacional útil; nunca mascarar erros. Sem segredos em logs, mensagens ou snapshots.
13. Interfaces entre UI, Core, CLI, MCP e runtimes são estáveis, pequenas e documentadas.
14. Nunca declarar uma feature pronta porque o código compila: o caminho operacional real precisa funcionar.
15. Falha introduzida pela sessão: corrigir antes de encerrar. Falha pré-existente fora do escopo: registrar objetivamente, sem virar reforma.

## Modelo mental do produto

O Cortex é um **control plane** desktop para executar e coordenar coding agents; não é um lançador de terminais. O núcleo controla Agents, Tasks, Executions, Processes, contexto, mensagens, recursos, permissões, recuperação e observabilidade. Diferenças entre CLIs ficam em adapters, contratos e capabilities. A UI mostra o sistema real: nenhum estado visual que o Core não conhece. CLI e MCP operam sobre os mesmos casos de uso do Core.

### As cinco entidades (nunca misturar — Plan §4)

| Entidade | É | Não é | Máquina de estados (dono único) |
| --- | --- | --- | --- |
| **Agent** | Executor persistente (ou efêmero por política): identidade, runtime, config, permissões | A tarefa; o processo | Agent Lifecycle — Agent Manager |
| **Task** | **O quê**: objetivo, dependências, política de retry | A tentativa; quem executa | Task Lifecycle — Orchestrator |
| **Execution** | **Uma tentativa** de uma Task, por um Agent, numa Session, com reserva e workspace; imutável ao terminar | A Task; o Process | Execution Lifecycle — Execution Manager |
| **Runtime Session** | Vínculo de conversa/uso de um Agent com um runtime (definição única: Plan §4.1) | O Process; a Execution | registro `OPENING/ACTIVE/CLOSING/CLOSED/LOST` — Agent Manager |
| **Process** | Processo do SO e sua árvore | O Agent; a Session | Process Lifecycle — Process Manager |

Regras que valem em **todas** as sessões:

- **Agent não tem `COMPLETED`.** Concluir trabalho é fato de Task/Execution. Estados do Agent: `CREATED, STARTING, READY, BUSY, STOPPING, STOPPED, FAILED, CRASHED, BLOCKED` (Plan §9.2). Nunca `IDLE`, `WORKING`, `WAITING`, `REVIEWING` no Agent.
- **Retry cria nova Execution** (ou `resume` explícito com `resumed_from_execution_id`); Execution terminal nunca é reaberta.
- **Cada máquina muda de estado só pelo seu dono**, reagindo a eventos/comandos; transição inválida é erro de domínio `InvalidStateTransition` e é testada.
- **Fronteiras (Plan §5.6):** Planner = o quê · Graph Validator = é válido? · Orchestrator = coordena a Task · Router = quem · Scheduler = quando · Supervisor = está correto? · Process Manager = como o processo é controlado · Resource Manager = há recursos?
- **Spawning** é pedido do Agent; o Cortex cria uma **Task filha** executada por Executions (Plan §26).
- **Isolamento** segue a Isolation Policy (`shared/locks/worktree/readonly`); worktree **não** é obrigatória (Plan §27.0).
- Todo evento tem `correlation_id` (e `causation_id` quando causado por outro evento/comando, a partir da V2: o envelope simples da V1.0/V1.5 não o tem — Plan §18.6).

## Convenções comuns a todas as sessões

Estas convenções valem para toda sessão e **não** são repetidas nelas.

### Protocolo de abertura
1. Ler este arquivo até a sessão atual (dependências) e as seções do `Plan.md` citadas.
2. Inspecionar árvore, entrypoints, configuração, dependências, testes e contratos públicos; localizar os módulos responsáveis (matriz Plan §59) e o ponto onde o estado é persistido.
3. Verificar como a UI fala com o Core; não criar segundo caminho de negócio.
4. Listar o menor conjunto de arquivos a alterar e a sequência (portas/contratos → domínio → infraestrutura → superfícies → testes).
5. Se o código real diverge do Plan, não presumir: aplicar a precedência acima e registrar a divergência.

### Padrões obrigatórios
- **Arquitetura:** camadas Presentation → Application → Domain ← Infrastructure (via portas); Core não conhece CLIs específicas; adapters só traduzem; persistência só por repositórios; IDs estáveis e independentes de nome exibido, posição ou PID; tempo e IDs injetados (`ClockPort`/`IdPort`) onde afetarem testes; snapshots imutáveis para consumidores.
- **Windows primeiro:** sem POSIX em caminho crítico sem equivalente; caminhos com espaço; encerramento da árvore de processos (Plan §47); sem polling agressivo (eventos/watchers, timers agrupados); buffers e logs com limite; filhos encerrados no shutdown.
- **Erros:** validar antes de operação cara ou destrutiva; erros estruturados `{code, category, message, cause?, remediation?, correlation_id}` (categorias usuário/integração/interna); nada de exceção engolida; retries sempre com teto e backoff.
- **UX:** loading/sucesso/falha/inativo coerentes com o Core; ações indisponíveis desabilitadas pelo estado real; erro compreensível sem stack trace; nenhuma métrica ou estado simulado; métrica ausente = "indisponível", nunca zero.
- **Observabilidade mínima:** toda transição de estado emite evento; todo comando carrega ou gera `correlation_id`.

### Testes (distribuídos nas tarefas)
Cada tarefa de comportamento tem seu teste (`Teste:`). Níveis: **domínio** (máquinas de estado válidas *e* inválidas, regras puras, com relógio/ID falsos); **contrato** (suite comum de `AgentRuntime`); **integração** (processo real simples, persistência, Git temporário); **falha** (matar processo, travar, estourar buffer, corromper snapshot); **concorrência** (start/stop simultâneos, reservas). Testes cobrem comportamento, não detalhe interno; retry não esconde teste instável; mocks só em unidade, nunca no lugar do caminho real quando ele existir.

### Encerramento comum (Definition of Done base — Plan §65)
Toda sessão só termina quando, além dos critérios próprios:
- [ ] Fluxo principal executado de ponta a ponta no ambiente real (não só compilar/mocks).
- [ ] Testes da sessão passam e as sessões anteriores não regrediram (reexecutar o roteiro de regressão da V1.0: criar Agent, iniciar runtime, ver saída, parar).
- [ ] Nenhum processo órfão após os testes; nenhum segredo em código, logs ou fixtures.
- [ ] Invariantes do Plan §60 relevantes verificadas por teste ou asserção.
- [ ] Diff revisado (sem código morto, comentários temporários, logs de debug); só arquivos necessários alterados.
- [ ] Documentação técnica e decisões de arquitetura registradas; limitações reais, migrações e mudanças de configuração anotadas.
- [ ] Nada de "Fora do escopo" implementado. Sessão marcada `[x]` somente agora.

### Relatório de encerramento (curto)
O que mudou em arquitetura e comportamento · limitações reais · migrações/config · validações executadas.

## Mapa de dependências e paralelismo

```text
V1.0   S1 ─► S3 ─┬─► S2 ─┐
                 └─► S4 ─┴─► S5 ─► S5.1 (terminal interativo nos Agent Cards)
V1.5   S5 ─┬─► S6 (MCP) ──────────────────────────┐
           ├─► S7 (adapters) ─┬─► S8 (Tasks) ─┬─► S9 (mensagens; precisa S6)  ─┐
           │                  │               ├─► S12 (routing) ───────────────┤
           │                  │               └─► S13 (CLI; task cmds) ────────┤
           │                  └─► S10 (skills) ─► S11 (hooks/behaviors; precisa S8) ┤
           └───────────────────────────────────────────────────────────────────┴─► S14 (docs) ─► S15 (landing)
V2     S16 (Process/Resource/State/Events) ─► S17 (Persistência/Recovery/Diagnostics) ─► S18 (Adapters v2)
       ─► S19 (Execution · Planner/Validator · Graph · Scheduler · Supervisor)
              ├─► S20 (Context)        ┐
              ├─► S21 (Isolamento)     ├─ paralelas entre si (S21 também precisa S17; S22 precisa S18)
              └─► S22 (Capability/Router/Policy) ┘
       ─► S23 (Spawning/Permissions/Autonomy; precisa S20+S21+S22) ─► S24 (Observability) ─► S25 (Integração/QA)
```

| Sessão | Depende de | Pode rodar em paralelo com | Precisa esperar |
| --- | --- | --- | --- |
| S1 | — | — | — |
| S3 | S1 | — | S1 |
| S2 | S1, S3 (lista/cria Agents reais) | S4 | S3 |
| S4 | S1, S3 | S2 | S3 |
| S5 | S2, S4 | — | S2 e S4 |
| S5.1 | S2, S4, S5 | S6, S7, S10 | S5 |
| S6 | V1.0 | S7, S10 | — |
| S7 | S4, S5 | S6, S10 | — |
| S8 | S3, S5, S7 | S6, S10 | S7 |
| S9 | S6, S8 | S10, S12 | S6 e S8 |
| S10 | S3, S7 | S6, S8 | — |
| S11 | S5, S8, S10 | S9, S12, S13 | S8 e S10 |
| S12 | S7, S8 | S9, S10, S11, S13 | S8 |
| S13 | S3, S5, S7, S8 | S9–S12 | S8 |
| S14 | S1–S13 | — | todas da V1.5 |
| S15 | S14 | — | S14 |
| S16 | V1.0 + V1.5 (evolui S5/S7/S8) | — | V1.5 |
| S17 | S16 | — | S16 |
| S18 | S7, S16, S17 | — | S17 |
| S19 | S8, S16, S17, S18 | — | S18 |
| S20 | S9, S10, S19 | S21, S22 | S19 |
| S21 | S17, S19 | S20, S22 | S19 |
| S22 | S12, S18, S19 | S20, S21 | S19 |
| S23 | S19, S20, S21, S22 | — | S20, S21 e S22 |
| S24 | S16–S23 | — | S23 |
| S25 | S1–S24 | — | S24 |

> **Ajustes de ordem em relação à versão anterior** (consistentes com o Plan §57–§58): (1) a lista/criação de Agents na UI (S2) depende do domínio de Agents (S3), então S3 executa antes de S2; (2) S11 passa a depender de S5 (Event Bus mínimo) e S8 (eventos de Task), não de S9; (3) S13 depende de S8 (comandos `task`); (4) o Graph Validator nasce na S19 com regras estruturais e **recebe** as regras de capability/policy (S22) e permission/quota (S23) por um ponto de extensão — sem dependência circular; (5) o Recovery é entregue **por camada**, junto de cada entidade (S5 → S17 → S19 → S21 → S25); (6) S20, S21 e S22 são paralelas depois da S19.

### Onde cada conceito nasce e evolui

| Conceito | V1.0 | V1.5 | V2 |
| --- | --- | --- | --- |
| Agent / Session / Process | S3–S5 (ciclo reduzido; Session interativa) | S7 adapters | S16 máquinas formais · S18 binding |
| Task | — | S8 (ciclo simples) | S19 (Task Lifecycle completo, grafo) |
| Execution | — | S8 (tentativa embutida **com os campos de Execution**) | **S19** (entidade de primeira classe) |
| Event Bus | S3 (pub/sub em memória, envelope simples) | idem | S16 (formal) · S17 (journal/replay) |
| Resource Manager | S5 (limite de processos, reserva ligada à Session) | idem | S16 (admissão) · S19 (reserva por Execution) |
| Recovery | S5 (agents ativos → `CRASHED`, órfãos) | — | S17 (Process/Session/Agent/Resources) · S19 (Execution/Task) · S21 (Worktrees/Locks) · S25 (matriz completa) |
| Terminal interativo embutido | S5.1 (transporte PTY e terminal nos cards, preservando protocolo do adapter) | evolui com capabilities/adapters S7/S18 | — |
| Isolamento | — | — | S19 (padrão `shared`, 1 escritor) · S21 (Isolation Policy completa) |

---

# Layout de referência da UI (fonte: `Cortex-layout/Cortex.dc.html`)

> O arquivo `Cortex-layout/Cortex.dc.html` é o **design aprovado** do app desktop. A UI é implementada em **React** replicando-o **fielmente**: mesma estrutura, mesmas medidas, cores, tipografia, estados visuais e comportamentos. `support.js` é o runtime da ferramenta de design e **não** entra no produto; `assets/logo.png` e `assets/logo-dark.png` sim. Tokens de cor seguem a skill `cortex:interface` (os valores do HTML já coincidem).
> **Regra de fidelidade:** o HTML define *como parece e se comporta*; o Core define *o que é verdade*. Os dados do HTML (agents `repo-triage`…, PIDs, eventos, mensagens do orchestrator, `31 / 62 steps`) são **placeholders do protótipo e nunca vão para a UI de produto**. Onde o Core ainda não fornece um dado, o elemento visual **existe** com *empty state* / `—` honesto; nunca valor inventado.

**Estrutura (3 zonas, `height:100vh`, `overflow:hidden`, fundo `#0D0F0E`)**
- **Loader (splash):** overlay fixo `z-index:100` com `logo.png` (112px) e barra de 2px (`#1C201D` / `#3B7055`) que preenche em 2,9s `cubic-bezier(0.3,0.1,0.3,1)`; some com fade de 0,35s. Em produção a duração real é o startup do Core (`ready`); mínimo visual curto, sem atraso artificial acima disso. Falha de startup substitui a barra por mensagem operacional.
- **Sidebar** (200px, `border-right:#2A2E2B`): marca (`logo.png` 18px + `CORTEX`, 12px/600, `letter-spacing:.16em`); seções `CORE` (Agents, Tasks, Context) · `SYSTEM` (Processes, Resources, Events) · `EXTENSIONS` (MCP, Tools) · `GLOBALS` (Skills, Hooks, Behaviours), rótulos 10px/500 `#686D69`; itens 28px, ícone SVG 14px (paths do HTML), selecionado `#1C201D` com ícone `#5E9E7A`, **item sem funcionalidade pronta** em `#686D69`, `cursor:default`, `title="Not available yet"`. Rodapé: `WORKSPACE` + caminho em mono (**do Core**, não `~/cortex/default` fixo) e *account menu* (avatar 24px `#315C46`, nome, papel; popover com `Account settings / Switch account / Sign out` — itens sem backend ficam desabilitados).
- **Main** (flex:1): header 40px (título 13px/600, contagem mono 11px, à direita `Show/Hide orchestrator` secundário + ação primária verde `New agent`/`Refresh`); barra de busca (input 26px, placeholder por tela, foco `border-color:#3B7055`) com rótulo de progresso global + barra de 3px apenas em Agents; corpo = grid de cards **ou** tabela.
- **Agents (grid de cards):** `repeat(auto-fill,minmax(320px,1fr))`, gap 12, card 300px de altura. *Frente:* ponto de estado + nome + ID curto mono + botão `Stats`; linha de tarefa; mini-terminal mono 11px (últimas ~9 linhas + prompt `$` com cursor `#3B7055`); barra de progresso + `step n/m`. *Verso (flip 3D `rotateY`, 0,5s `cubic-bezier(0.4,0,0.2,1)`, `backface-visibility:hidden`):* tabela chave/valor (state, step, elapsed, pid, model, temperature, tool calls, tools, workdir) + ações `Pause/Stop/Edit` + botão `Terminal`. Card selecionado: borda e `inset box-shadow` `#315C46`; clique no botão não propaga seleção.
- **Processes (tabela):** colunas `PID, PPID, Command, Owner, Kind, Started, Memory` (`64 64 minmax(150px,1fr) 150 90 90 80`, `min-width:780`), cabeçalho sticky 26px, linhas 28px mono 11px; filtro por PID/comando/owner; empty state `No processes match the filter.`.
- **Orchestrator** (painel direito `clamp(280px,26vw,360px)`, `#151816`, aberto por padrão, alternável): cabeçalho com `ready`; lista de mensagens (autor mono 10px — `orchestrator` `#5E9E7A`, `you` `#A5AAA6` —, hora, texto `pre-wrap`); rodapé com `context: <agent (id)> | workspace`, textarea 3 linhas (`Enter` envia, `Shift+Enter` quebra linha) e `Send`.

**Mapa elemento → fonte de verdade (o que cada sessão liga)**

| Elemento do layout | Fonte real | Sessão |
|---|---|---|
| Nome, ID curto, ponto de estado, contagem `n running`, busca, `New agent` | Agents/Projects do Core (estado = enumeração da máquina de estados) | S2 |
| Detalhe/verso do card: state, workdir, runtime, timestamps | Agent (S3) | S2 |
| Mini-terminal real da frente do card, `pid`, ações `Stop`, `Restart` | Session/Process e runtime (S4/S5); terminal interativo PTY/ConPTY (S5.1) | S4–S5.1 |
| Tabela Processes | Process Manager (S4/S5) | S5 |
| `step n/m`, progresso global, `current task`, `Pause`, `elapsed`, `tool calls`, `tools`, `model`, `temperature`, `Edit` | Task/Execution/MCP/skills (S7+) | ≥S7 |
| Painel Orchestrator (conversa e dispatch) | Orchestrator (S8/S9) | S8 |
| Itens Tasks, Context, Resources, Events, MCP, Tools, Skills, Hooks, Behaviours | cada sessão que cria a entidade habilita o item | S6–S24 |

Até a sessão correspondente, o elemento fica **visível porém inerte e rotulado** (`—`, `Not available yet`, botão desabilitado com `title`), sem texto/estado simulado. A S5.1 substitui o placeholder do mini-terminal por uma sessão de terminal real no Agent Card.

---

# V1.0 — Fundação

**Objetivo da V1.0:** provar que o Cortex existe como aplicação desktop, mantém Agents e controla pelo menos um runtime real. Escopo da V1.0: `Project · Agent · Runtime (um adapter) · Runtime Session (interativa) · Process · UI · persistência básica · lifecycle básico` (Plan §54).

**A V1.0 permanece pequena.** Não existem Task, Execution, Planner, Scheduler, Orchestrator, Supervisor, routing, Message Bus, MCP, skills, hooks, spawning, worktrees, journal ou dashboard. Mas o modelo já respeita as fronteiras Agent ≠ Session ≠ Process, para que Task/Execution entrem depois sem reescrita. Ordem de execução: **S1 → S3 → (S2 ∥ S4) → S5**.

## [x] Sessão 1 — Fundação do projeto

**Plan:** §5, §6, §7, §0.4, §47.13 · **Depende de:** — · **Paralela com:** —

**Objetivo:** estabelecer o esqueleto técnico do Cortex (camadas, entrypoint, configuração, logging, storage mínimo, lifecycle) sem resolver orquestração.

**Por que existe:** todas as sessões seguintes dependem de fronteiras de camada corretas e de um ciclo de vida do app previsível. Errar aqui gera retrabalho em tudo.

**Componentes afetados:** composition root, Application layer (esqueleto da Cortex API), Domain (esqueleto), Infrastructure (config, logger, storage), lifecycle do app.

**Tarefas**
- [x] 1.1 Criar a separação Presentation / Application / Domain / Infrastructure com a regra de dependência `Presentation → Application → Domain ← Infrastructure` (Plan §6.5).
  - Teste: verificação automática (lint de imports ou teste de arquitetura) que falha se Domain importar Infrastructure ou Presentation.
- [x] 1.2 Definir **um** entrypoint/composition root que monta as dependências e implementa o ciclo `startup → ready → drain → stop` (Plan §6.6, §7.2).
  - Teste: iniciar e encerrar a app em teste de integração; ordem das fases verificada; segundo encerramento é idempotente.
- [x] 1.3 Configuração explícita: schema, valores padrão conservadores, carregamento determinístico e **validação na inicialização** com erro acionável (campo, motivo, correção).
  - Teste: config válida, config com campo inválido e config ausente (usa defaults) produzem os resultados esperados; mensagem de erro cita o campo.
- [x] 1.4 Logger central estruturado (nível, módulo, `correlation_id`) com **redaction** de segredos na borda.
  - Teste: um valor marcado como segredo nunca aparece na saída do logger.
- [x] 1.5 Portas usadas já nesta sessão: `StoragePort`, `ClockPort`, `IdPort`, `LogPort`, `FilesystemPort` (nenhuma outra porta sem consumidor real). Geração de IDs únicos e estáveis.
  - Teste: Domain testável com relógio e gerador de ID falsos.
- [x] 1.6 Storage mínimo para configuração essencial com **escrita atômica** e `schema_version` em todo registro persistido.
  - Teste: interromper a escrita no meio (simulado) nunca deixa arquivo parcialmente válido; leitura de versão desconhecida gera erro estruturado.
- [x] 1.7 Descoberta centralizada dos diretórios do Cortex (dados, logs) e **trava de instância única** por diretório de dados (invariante I-L3).
  - Teste: segunda instância no mesmo diretório é recusada com mensagem clara.
- [x] 1.8 Modelo de erro estruturado `{code, category, message, cause?, remediation?, correlation_id}` e `InvalidStateTransition {machine, from, to}` como tipo base.
  - Teste: erros preservam a causa original.
- [x] 1.9 Registrar em documento curto (ADR) as decisões tecnológicas tomadas (motivo, benefício, trade-off, impacto) — Plan §0.4.

**Validação:** iniciar a aplicação com config válida e inválida; confirmar log estruturado, diretório de dados criado, segunda instância recusada, encerramento limpo sem processos remanescentes.

**Critérios de conclusão**
- [x] A app inicia, valida a config, loga com contexto, persiste o essencial e encerra limpa, em execução real no Windows.
- [x] Existe um único entrypoint; UI/Presentation não acessa persistência diretamente (verificado por teste de arquitetura).
- [x] Erro de configuração é acionável (campo + correção).
- [x] Decisões tecnológicas registradas.

**Fora do escopo:** Agents, UI de produto, processos, runtimes, eventos, portas sem consumidor (Process, Git, ResourceProbe), banco/ferramenta de persistência além do mínimo necessário, MCP, CLI.

## [x] Sessão 2 — Interface inicial

**Plan:** §36, §37 (subconjunto), §6.1 · **Depende de:** S1, S3 · **Paralela com:** S4

**Objetivo:** construir em **React** o app desktop **idêntico ao `Cortex-layout/Cortex.dc.html`** (ver "Layout de referência da UI"), ligado ao **estado real** do Core: lista e cria Projects e Agents; todo o resto do layout existe, mas inerte até a sessão dona do dado.

**Por que existe:** dá ao usuário o primeiro ponto de contato, fixa o design system definitivo e prova o caminho UI → Cortex API → Core sem lógica de negócio na UI.

**Componentes afetados:** Presentation (React: shell, loader, sidebar, header/busca, grid de cards, painel Orchestrator, formulários), cliente da Cortex API, assinatura de eventos.

**Tarefas**
- [x] 2.1 **Fundação visual React:** tokens de cor/tipografia como CSS variables (valores do HTML/`cortex:interface`); fontes Inter e JetBrains Mono **empacotadas localmente** (sem Google Fonts em runtime); `logo.png`/`logo-dark.png` em assets; reset (`box-sizing`, scrollbar escura, `::placeholder`, `-webkit-font-smoothing`). Sem biblioteca de UI/CSS nova (dependência só se justificada).
  - Teste: snapshot dos tokens; ausência de requisição de rede externa para fontes.
- [x] 2.2 **Shell e Loader:** layout de 3 zonas (sidebar 200px + main + painel Orchestrator), loader com logo e barra de progresso/fade conforme o HTML, atrelado ao `ready` do Core; barra/área de status do Core (versão, `ready`, erros de startup com mensagem operacional).
  - Teste: renderização com Core em `ready` e com falha de startup; loader some só após `ready`.
- [x] 2.3 **Sidebar:** marca, 4 seções e 11 itens com os ícones SVG do HTML; estados selecionado/habilitado/indisponível (`Not available yet`); rodapé com `WORKSPACE` (caminho real do Core) e account menu (itens sem backend desabilitados). Somente `Agents` habilitado nesta sessão.
  - Teste: item indisponível não navega; navegação por teclado; item selecionado marcado.
- [x] 2.4 **Cliente da Cortex API na UI** (comandos e consultas); a UI **não** importa Domain nem Infrastructure.
  - Teste: teste de arquitetura de imports da camada de apresentação.
- [x] 2.5 **Tela Agents:** header (título, `n agents`, `Show/Hide orchestrator`, `New agent`), busca por nome/ID, grid de cards idêntico ao HTML (frente + verso com flip 3D, seleção, `stopPropagation` nos botões). Frente: ponto de estado **real**, nome, ID curto, runtime; campos sem fonte (task, mini-terminal, `step n/m`, progresso global) ficam como empty state/`—`/ocultos conforme o mapa do layout. Verso: apenas campos reais (state, runtime, workdir, timestamps); `Pause/Stop/Edit/Terminal` desabilitados com `title`. *Empty state* para zero Agents/Projects e *No agents match the filter.*
  - Teste: lista vazia, lista com Agents em cada estado; nenhum estado visual fora da máquina de estados do Agent; flip não altera seleção; filtro.
- [x] 2.6 **Painel Orchestrator:** estrutura completa (cabeçalho, lista, `context:`, textarea com `Enter`/`Shift+Enter`, `Send`) e alternância; sem Orchestrator no Core, o cabeçalho mostra `unavailable`, a lista mostra empty state honesto e o envio é desabilitado. **Nenhuma resposta ou mensagem simulada.**
  - Teste: toggle; `context:` acompanha o Agent selecionado (`workspace` sem seleção); envio desabilitado.
- [x] 2.7 **Fluxos "Novo projeto" e "Novo agente"** (ação primária do header): formulário com **somente** os campos suportados pelo Core, validação de nome/runtime/caminho (o `runtime_id` é validado pela `RuntimeRegistryPort`, que só tem runtimes registrados a partir da S4: a validação real do fluxo "Novo agente" precisa da S4 ou de `start_with` com um registry de teste), persistência só após validação, erro inline em falha, no mesmo vocabulário visual (inputs 26px, foco `#3B7055`, botão primário `#315C46`).
  - Teste: criação válida atualiza a lista **sem reiniciar** a app; criação inválida mostra erro inline e não persiste.
- [x] 2.8 Assinatura dos eventos `agent.*` para atualizar cards/detalhe em tempo real, sem polling.
  - Teste: uma transição de estado no Core aparece na UI sem ação do usuário.

**Validação:** abrir a app e comparar lado a lado com `Cortex.dc.html` (loader, sidebar, header, card frente/verso, Orchestrator aberto/fechado); criar Project e Agent (no app real, criar Agent exige o runtime registrado pela S4; antes dela, só via `start_with`, conforme 2.7), fechar e reabrir: dados e estados reaparecem; forçar falha de criação e ver erro inline.

**Critérios de conclusão**
- [x] Layout visualmente equivalente ao HTML (estrutura, medidas, tokens, tipografia, animações, hover/foco).
- [x] Nenhum estado, métrica ou dado simulado na UI: nada do conteúdo de exemplo do HTML aparece no produto.
- [x] A UI só chama a Cortex API; mesma operação feita por teste de Application produz o mesmo efeito.
- [x] Empty states, loading e erro tratados; elementos sem dado real inertes e rotulados.

**Fora do escopo:** start/stop/terminal/logs e tabela Processes (S4–S5), progresso por step, Tasks, Orchestrator funcional (S8+), Resources/Events/MCP/Tools/Skills/Hooks/Behaviours, qualquer ação não suportada pelo Core.

**Registro de implementação (ADR 0004; pedido do usuário "S2: UI inicial, só Agents"):** Vite + React + TypeScript + Vitest; tipos IPC escritos à mão; commands e ponte de eventos no host Tauri (`apps/desktop/src-tauri`). O pedido do usuário **prevaleceu sobre o "Fora do escopo" acima** e incluiu Start, Stop, envio de instrução e saída do Agent (S4 já existia); Restart, `pid`, mini-terminal e a tabela Processes vieram com a 5.6 (ADR 0005).

**Fechamento (2026-10-05, mesma conversa da S5; decisões confirmadas com o usuário, ADR 0004 revisto):** 2.3: rodapé da sidebar com `WORKSPACE` = diretório de dados informado pelo Core (`CoreStatusDto.data_dir`/`data_dir_display`, home abreviado como `~`, caminho completo no `title`), estado compacto do Core (fase e versão, exigidos pela 2.2) e account menu só com placeholders `—` (o Core não tem contas), popover com os 3 itens desabilitados. 2.6: o painel direito do design mostra por padrão o **Orchestrator** (`unavailable`, *empty state* honesto, textarea e `Send` desabilitados, `context:` acompanha o Agent selecionado ou `workspace`) e uma aba **Console** com o console do Agent selecionado; o botão do header oculta/mostra o painel com o rótulo da aba ativa. Equivalência visual: header `New agent`, rótulo de progresso global `—` e trilho de 3px vazio, card com `Stats`/`Terminal`, linha de tarefa com estado · runtime · projeto, faixa `step —` inerte; conferida lado a lado com `Cortex.dc.html` a 1280×800 e por medidas de caixa. **Divergências registradas:** abas no cabeçalho do painel (decisão do usuário); placeholder de busca "name, ID or runtime" (não há task); mini-terminal sem horário nem cor por evento (a saída do Core não os tem); diálogo de criação mantém "Add agent"/"Create agent"; tabela Processes com 812px mínimos (780 + padding). Validação: Vitest (202), host, e E2E na janela real com o Claude Code (25/25 checks, incluindo Orchestrator `unavailable`, `WORKSPACE` e placeholders da conta).

## [x] Sessão 3 — Gerenciamento básico de agentes

**Plan:** §4, §8, §9.1–9.2, §18.1, §30.3 (V1.0) · **Depende de:** S1 · **Paralela com:** — (S2 e S4 dependem dela)

**Objetivo:** criar o domínio de **Project** e **Agent** com CRUD persistente, máquina de estados do Agent (subconjunto V1.0) e o Event Bus mínimo, mantendo UI e Core desacoplados.

**Por que existe:** Agent é a entidade central da V1.0; UI (S2), runtime (S4) e controle (S5) precisam de uma identidade e de um ciclo de vida corretos, independentes de Session e Process.

**Componentes afetados:** Domain (Project, Agent, Agent Manager, state machine), Application (casos de uso), Infrastructure (repositórios, Event Bus em memória), eventos `agent.*`.

**Tarefas**
- [x] 3.1 Entidade **Project** mínima: `project_id`, nome, caminho raiz (validado: existe e é diretório), timestamps. Casos de uso `CreateProject`, `ListProjects`.
  - Teste: caminho inexistente é rejeitado com erro estruturado; ID estável entre reinícios.
- [x] 3.2 Entidade **Agent**: `agent_id` (estável), `display_name` (separado do ID), `project_id`, `runtime_id`, `config` (sem acoplar a CLI específica), `state`, `lifecycle_policy` (`persistent` por padrão), `origin` (`user`), timestamps. **Sem** campos de Task/Execution/Process.
  - Teste: renomear `display_name` não altera `agent_id`; objeto exposto é snapshot imutável.
- [x] 3.3 Máquina de estados do Agent, subconjunto V1.0, com **Agent Manager** como único dono: `CREATED→STARTING→READY→STOPPING→STOPPED`, mais `FAILED` e `CRASHED`; tabela de transições válidas e `InvalidStateTransition` para as demais. Sem `COMPLETED`, `IDLE`, `WORKING`, `BUSY`.
  - Teste: tabela completa — toda transição válida passa; as inválidas (ex.: `CREATED→READY`, `STOPPED→READY`) são rejeitadas e não alteram o estado.
- [x] 3.4 `AgentRepository` com persistência atômica do **Durable Domain State** (definição + estado lógico) e `schema_version`.
  - Teste: criar → reiniciar o repositório → agente e estado voltam; ID duplicado é rejeitado.
- [x] 3.5 Casos de uso na Cortex API: `CreateAgent`, `GetAgent`, `ListAgents`, `UpdateAgentConfig` (só sem Session ativa), `RemoveAgent` (só em `CREATED/STOPPED/FAILED/CRASHED`; depois, novas operações no ID falham). Validação centralizada (nome, runtime registrado, projeto existente).
  - Teste: `CreateAgent` não cria Session nem Process (criado ≠ iniciado); operações em Agent removido retornam erro.
- [x] 3.6 **Event Bus mínimo em memória**: `publish/subscribe`, envelope `{event_id, type, timestamp, source, correlation_id, payload}`, subscriber com falha isolado (não derruba o publisher nem os demais), cleanup de subscriptions. Eventos `agent.created`, `agent.state_changed` e um evento por transição.
  - Teste: subscriber que lança exceção não impede entrega aos outros; toda transição válida publica evento com `from`, `to`, `reason`.

**Validação:** script/teste que cria Project e Agents, reinicia o Core, lista e remove; confirma que nenhum processo é criado.

**Critérios de conclusão**
- [x] Agent tem ID estável, `display_name` separado, runtime, config, estado e timestamps, persistidos e recuperados.
- [x] Todas as transições passam pela máquina de estados do Agent Manager; inválidas são rejeitadas e testadas.
- [x] Criar Agent não inicia nada; UI/CLI/MCP (futuros) usarão os mesmos casos de uso.
- [x] Event Bus mínimo entrega eventos com `correlation_id` e isola subscribers com defeito.

**Fora do escopo:** iniciar Agents, Session/Process, `BUSY`, Task/Execution, journal, replay, catálogo versionado de eventos, permissões completas, skills.

**Registro de implementação (ADR 0002):** `RuntimeRegistryPort` mínima (a produção só registra runtimes a partir da S4; `start_with` é o ponto de injeção); persistência por coleção (`projects.json`, `agents.json`); eventos por transição = `agent.state_changed` + o específico; `Project` guarda só `created_at`; `update_agent_config` não publica evento (decidir com o catálogo da 5.7); comandos de escrita só em `READY` (`core.not_ready`).

**Revisão de endurecimento (ADR 0002 §7):** `STOPPED` espera os casos de uso já admitidos e, depois dele, toda chamada (inclusive leitura) é recusada sem tocar log nem dados (I-L3); falhas na fronteira registram mensagem e cadeia de causas; coleção com ID repetido é `storage.corrupt_record`; `ErrorCategory` exportada pela Cortex API; nenhum nome de runtime no Domain.

## [x] Sessão 4 — Primeiro runtime

**Plan:** §10, §11, §12 (subconjunto), §4.1, §9.5–9.6, §47 · **Depende de:** S1, S3 · **Paralela com:** S2

**Objetivo:** integrar **um** CLI real através de um adapter e provar que o Cortex inicia, envia entrada, captura saída e encerra, com Session e Process distintos do Agent.

**Por que existe:** valida o desenho Agent ≠ Session ≠ Process contra a realidade (Windows, árvore de processos, stdout/stderr) antes de construir qualquer coisa em cima.

**Componentes afetados:** `ProcessPort` + Process Manager mínimo, Runtime Session, primeiro Runtime Adapter, Agent Manager (start/stop), eventos `session.*`/`process.*`/`agent.output`.

**Tarefas**
- [x] 4.1 Process Manager mínimo atrás de `ProcessPort`: lançar com stdin/stdout/stderr controlados (stdout e stderr **separados**), registrar `process_id`, PID e `start_time`, encerrar a **árvore** de forma gracioso→forçada (Plan §12.6, §47.1/47.9). Process tem **um** owner lógico (a Session). Estados do Process: `CREATED→STARTING→RUNNING→STOPPING→EXITED|CRASHED|KILLED` (e `LOST`, usado no restart).
  - Teste: integração com processo real simples — saída separada, término gracioso e forçado, nenhum filho remanescente; `EXITED→RUNNING` é inválido.
- [x] 4.2 **Runtime Session** (definição única do Plan §4.1): entidade com `session_id`, `agent_id`, `runtime_id`, `process_id` principal, estado `OPENING→ACTIVE→CLOSING→CLOSED` (e `LOST`); no máximo **um** Process principal ativo; dono: Agent Manager.
  - Teste: Session sem Process principal não fica `ACTIVE`; fechar Session encerra seu Process.
- [x] 4.3 Contrato mínimo `AgentRuntime` (`start`, `send`, `stop`, `events`, `health`) e **um** adapter real para o CLI escolhido conforme o ambiente (descobrir o executável ou aceitar caminho explícito; não presumir instalação), cujo `runtime_id` o composition root registra na `RuntimeRegistryPort` criada na S3. Strings/flags do CLI ficam **só** no adapter.
  - Teste: adapter falso determinístico cumpre o contrato (base da suite de contrato futura); teste real com o CLI quando instalado; executável ausente → erro estruturado com remediação.
- [x] 4.4 Fluxo de start no Agent Manager: `Agent CREATED/STOPPED → STARTING`, abre Session (`OPENING→ACTIVE`), Agent `READY` quando o adapter reporta pronto; falha em qualquer passo desfaz o que foi criado (Process/Session) e leva o Agent a `FAILED`/`CRASHED` com causa.
  - Teste: falha injetada em cada passo deixa zero Processes/Sessions vivos.
- [x] 4.5 Entrada e saída: `SendToAgent` entrega texto ao CLI; saída vira `agent.output` (stdout/stderr distintos, ordem aproximada preservada) com **buffer limitado** (ring buffer) e sem persistir stdout inteiro.
  - Teste: saída acima do limite é truncada com marcador; entrada chega ao processo.
- [x] 4.6 Morte inesperada: o Process Manager emite `process.crashed`; o Core traduz: Process `CRASHED`, Session `LOST`/`CLOSED`, Agent `CRASHED` com causa. Nenhum handler/watcher vivo após o término.
  - Teste: matar o processo externamente produz exatamente essa cadeia de estados, em ordem, sem vazamento de handles.
- [x] 4.7 Eventos `session.opened/closed/lost`, `process.started/exited/crashed/killed` com `correlation_id`.

**Validação:** com o CLI real: criar Agent → start → enviar uma entrada → ver saída → stop; repetir matando o processo por fora; conferir ausência de órfãos no gerenciador de tarefas.

**Critérios de conclusão**
- [x] CLI real iniciado, controlado e encerrado; não é mock.
- [x] Um Process pertence a exatamente uma Session, que pertence a um Agent; PID nunca é identidade.
- [x] Falha de start e morte inesperada produzem estados e mensagens corretos; zero órfãos.
- [x] Core não contém strings específicas da CLI.

**Fora do escopo:** múltiplos runtimes (S7), `AgentRuntime` completo (`pause/resume/models/capabilities`, S18), limite de processos e restart (S5), Task/Execution, métricas de CPU/RAM, fila de admissão, persistência de Process.

**Registro de implementação (ADR 0003):** runtime escolhido após sondar os CLIs instalados: Claude Code (`stream-json`, handshake `initialize` sem chamar o modelo, parada por EOF no stdin); Codex descartado por ora (`app-server` experimental; `exec` é `per_turn`). Adapter em crate próprio (`cortex-runtime-claude-code`, só depende do Domain). Process Manager = `LocalProcesses` (`windows-sys`: processo suspenso → Job Object com kill-on-close → retomado). Session no `SessionRegistry` (Domain, volátil), separado do `AgentManager`. Start/stop do usuário em conflito = `agent.state_conflict`. Falha antes de `READY` → `FAILED`; saída não pedida depois → `CRASHED` (inclusive código 0). A causa fica persistida em `Agent.last_failure`. `agent.output` fica fora do Event Bus: ring buffer por Agent lido por cursor. Shutdown = `DRAINING` → `stop_running_agents` → `STOPPED`. **Desvios:** `health` não entrou no contrato por não ter consumidor (vem com a 7.5). O `start_time` da 4.1 é o `timestamp` de `process.started`; a hora de criação do SO, para validar PID, vem com o recovery (5.4). A config do Agent aceita só `model`, e `--permission-prompts none` nega o que pediria aprovação até o Permission System (V2).

## [x] Sessão 5 — Controle básico

**Plan:** §12.6, §13 (V1.0), §31.2 (subconjunto), §10, §54.2 · **Depende de:** S2, S4 · **Paralela com:** —

**Objetivo:** transformar o protótipo em um controlador utilizável: start/stop/restart idempotentes, ownership, limite básico de processos, recovery mínimo no boot e interface de runtime estável para adapters futuros. **Fecha a V1.0.**

**Por que existe:** garante que "nenhum Agent duplicado, nenhum órfão, nenhum estado mentiroso" antes de qualquer coordenação.

**Componentes afetados:** Agent Manager, Process Manager, reserva de recursos mínima, `AgentRuntime` (contrato), recovery mínimo, UI (controles).

**Tarefas**
- [x] 5.1 `StartAgent`, `StopAgent`, `RestartAgent` **idempotentes**, serializados por Agent: start em Agent `STARTING/READY` devolve o estado atual; stop em Agent parado não é erro; restart preserva identidade e configuração (Session e Process novos).
  - Teste: chamadas concorrentes de start produzem **um** Process; stop duplo é inofensivo.
- [x] 5.2 Limite básico `max_active_processes` (config) com reserva **ligada à Session**: `request/release`; acima do limite o start é recusado com erro estruturado `resource.limit_reached` (sem fila nesta fase); a reserva é liberada em sucesso e falha.
  - Teste: N+1º start recusado; liberar um slot permite o seguinte; falha de start libera a reserva.
- [x] 5.3 Encerramento do Cortex: modo `drain`; todos os Agents ativos viram `STOPPING→STOPPED` (Sessions fechadas, Processes encerrados em duas fases, timeout global); nenhum filho remanescente. Evoluir o mecanismo existente (o `CortexApi` já recusa comandos em `DRAINING` e espera os admitidos antes de `STOPPED` — ADR 0002 §7), não criar outro.
  - Teste: fechar a app com 2 Agents ativos deixa zero processos filhos.
- [x] 5.4 **Recovery mínimo no boot** (Plan §31.2, passos Process/Session/Agent): persistir `pid + start_time + marker` do Process; no startup, Agent persistido em `STARTING/READY/STOPPING` sem Process confirmado → `CRASHED`; Process vivo com marker do Cortex e sem Session válida → encerrar a árvore após validar identidade (nunca por nome); idempotente.
  - Teste: simular crash do Cortex com processo vivo e com processo morto; reexecutar o recovery 2× produz o mesmo estado; PID reutilizado por outro programa não é tocado.
- [x] 5.5 Finalizar o contrato `AgentRuntime` mínimo versionado (`contract_version`) e documentá-lo como ponto de extensão para a S7; adapter da S4 passa a implementá-lo sem mudanças no Core.
  - Teste: suite de contrato inicial reutilizável por novos adapters.
- [x] 5.6 UI (no layout do HTML): botões Start/Stop/Restart (verso do card e header) habilitados **apenas** conforme o estado real; mini-terminal da frente do card e `pid` alimentados pela Session/Process reais; **habilitar o item `Processes` e a tabela `PID/PPID/Command/Owner/Kind/Started/Memory`** com Processes reais (memória só se o Core a medir, senão `—`); área de saída e campo de entrada quando o runtime suporta `send`.
  - Teste: botão desabilitado em estado inválido; erro de limite aparece de forma operacional.
- [x] 5.7 Catálogo básico de eventos da V1.0 (`agent.*`, `session.*`, `process.*`, `core.*`) como constantes únicas (sem versionamento formal).

**Validação:** roteiro completo da V1.0: criar Agent → iniciar runtime real → enviar entrada → ver saída → parar → reiniciar → fechar o Cortex com Agent ativo → reabrir e conferir estados e ausência de órfãos.

**Critérios de conclusão (fecha a V1.0)**
- [x] Usuário cria Agent, vê estado real, inicia CLI real, interage, para e reinicia sem órfãos.
- [x] Limite de processos é respeitado; start/stop/restart idempotentes.
- [x] Reiniciar o Cortex preserva definições dos Agents e corrige estados ativos para `CRASHED` com causa.
- [x] Falhas (executável ausente, processo morreu) têm mensagens operacionais; código em camadas, UI sem CLIs.

**Fora do escopo:** fila de admissão e fairness (S16), CPU/RAM (S16/S24), múltiplos runtimes (S7), Task/Execution, `BUSY`, journal, Supervisor, restart automático ou crash loop (S19), qualquer MCP/CLI do Cortex.

**Registro de implementação (ADR 0005; decisões confirmadas com o usuário):** idempotência conforme o Plan §7.3/§51.2: start em `STARTING/READY` e stop em Agent parado ou já em `STOPPING` devolvem o snapshot atual, sem esperar; `agent.state_conflict` continua para start/restart em `STOPPING`, `send` fora de `READY` e start interrompido por stop. Admissão atômica: `AgentManager::request_start` abre a Session (que reserva o slot) sob o lock de mutação; os fatos de um start são cercados pela Session dele (`transition_if` + `SessionRegistry::is_current`), e uma saída entre o handshake e a abertura da Session vira falha de start. `resources.max_active_processes` (padrão **6**, faixa 1–32); `ProcessSlots` com `ProcessReservation` liberada no `Drop` da entrada da Session; sem fila nem evento `resource.*`. Shutdown com paradas em paralelo e prazo global de 30 s. Recovery: `processes.json` gravado antes de retomar o processo suspenso (PID + hora de criação do SO + executável), órfão confirmado tem a árvore encerrada, Agents `STARTING/READY/STOPPING` → `CRASHED` (`recovery.cortex_restart`), `core.recovery_completed`. Contrato `RUNTIME_CONTRACT_VERSION = 1` e suite `cortex_domain::testing::runtime_contract` (FakeRuntime e Claude Code). UI: Restart (console e verso do card), `pid`, mini-terminal com a saída estruturada (lida só para Agents vivos), tela Processes (memória `—`). Validação: E2E na janela real com o Claude Code (criar, iniciar, Processes, enviar, restart, stop, crash forçado do Cortex → recovery, 2 Agents fechados sem órfãos, limite 1 recusado com remediação) e testes Rust/Vitest. A parte da 5.6 que o registro da S2 listava como faltante (Restart, `pid`, mini-terminal, Processes) foi entregue aqui; com o fechamento da S2 na mesma conversa (2.3, 2.6 e equivalência visual), **a V1.0 está concluída**.

## [x] Sessão 5.1 — Terminal interativo real nos Agent Cards

**Plan:** §4.1, §10–12, §36–37, §47, §54.2, §57–59, §60, §65 · **Depende de:** S2, S4, S5 · **Paralela com:** S6, S7, S10 · **Precisa esperar:** S5

**Objetivo:** oferecer, em cada Agent Card, uma visão interativa e em tempo real do terminal da Runtime Session daquele Agent, incluindo a interface CLI/TUI real, entrada bidirecional e redimensionamento, sem misturar identidade do Agent, estado da Session e estado do Process.

**Por que existe:** a saída estruturada da S4 alimenta a interface atual, mas não representa fielmente uma CLI interativa com cursor, redraw e sequências ANSI. A área de terminal aprovada no card deve mostrar a sessão real, sem um emulador artesanal nem uma segunda execução do Agent.

**Componentes afetados:** Process Manager/`ProcessPort` e adapter de terminal local (PTY/ConPTY); transporte IPC Tauri; cliente e componentes React dos Agent Cards; composição, configuração, contratos e testes. Inspecionar o design aprovado em `Cortex-layout/Cortex.dc.html` (às vezes referido como `cortex-design`; esse é o artefato existente no repositório) e implementar o elemento no slot do mini-terminal.

**Arquitetura pretendida**

```text
Agent Card (terminal emulator existente no frontend)
   ⇅ bytes + resize, IPC limitado e associado a agent/session
Host Tauri / Presentation
   ⇅ comandos e eventos/slices de terminal; sem regras de domínio
Application / Agent Manager ─── Runtime Session / Process ownership
   ⇅ porta de terminal interativo
Infraestrutura Windows (PTY via ConPTY) ─── CLI real

Mesmo Process/Session e mesmo adapter também mantêm o protocolo estruturado da S4.
```

**Tarefas**
- [x] 5.1.1 Inspecionar o Process Manager, a porta `ProcessPort`, o adapter Claude Code, o buffer/cursor `agent_output`, o IPC Tauri e a UI S2/S5; registrar no ADR da sessão o contrato escolhido, os limites observados e a biblioteca/emulador de terminal frontend já existente ou adotado. Reutilizar dependências presentes; qualquer dependência nova deve ser necessária e justificada.
- [x] 5.1.2 Definir uma porta estreita de I/O terminal vinculada à `session_id` e ao Process já pertencente à Session: bytes do terminal, escrita de input, atualização de dimensões e encerramento. A infraestrutura Windows cria o pseudoterminal com **ConPTY** e conecta o lado cliente ao processo existente; o Process Manager continua sendo o único dono de spawn, handles, árvore e encerramento. Não iniciar um segundo CLI/Process para desenhar o terminal.
  - Teste: contrato de porta valida vínculo e lifecycle; teste Windows com processo interativo real confirma criação, leitura, escrita, resize e encerramento sem handles/filhos órfãos.
- [x] 5.1.3 Preservar o handshake e o canal estruturado `stream-json` do Claude Code da S4, incluindo `initialize`, readiness, eventos normalizados, erros, saída/exit e `SendToAgent`. Separar bytes destinados à renderização de terminal do protocolo estruturado conforme o contrato real do adapter. O buffer circular/cursor e os DTOs existentes de `agent_output` permanecem válidos para console/logs, fallback e diagnóstico. **Não quebrar nem substituir o runtime NDJSON da S4 por PTY, texto bruto ou scraping da tela.** Qualquer mudança necessária ao protocolo exige justificativa técnica documentada, contrato versionado/migração, compatibilidade e testes de regressão; não é autorizada implicitamente por esta sessão. Se o CLI não oferecer integração simultânea dos dois canais no mesmo processo, registrar evidência e apresentar desenho compatível antes de alterar esse contrato.
  - Teste: suite de regressão estruturada verifica handshake, entrada, eventos/respostas, stdout/stderr, truncamento/cursor e encerramento; terminal anexado não consome nem corrompe mensagens NDJSON.
- [x] 5.1.4 Usar o terminal emulator existente no frontend (por exemplo, xterm.js se já estiver adotado); encaminhar bytes e dimensões a ele para ANSI, cursor, cores, redraw e scrollback. Não implementar parser ANSI, máquina de cursor, layout/renderer de terminal ou escape handling manualmente na UI. React/IPC só adaptam lifecycle, foco, resize e transporte.
  - Teste: componente renderiza sequências ANSI/redraw via emulator, mantém interação isolada por Agent Card e não interpreta bytes como HTML.
- [x] 5.1.5 Integrar um terminal por Agent Card, sempre ligado ao `agent_id` e à Session ativa correta. Card sem Session/runtime incompatível mostra empty state e controle desabilitado honesto; seleção, flip do card, cards simultâneos e montagem/desmontagem não podem redirecionar bytes a outro Agent. A sessão pode ser aberta no card sem substituir a área de logs/console existente, que permanece disponível como saída estruturada.
  - Teste: dois Agents simultâneos têm input/output isolados; seleção/remontagem e eventos atrasados de Session encerrada não vazam para o card atual.
- [x] 5.1.6 Transmitir output incremental em tempo real e input de teclado com backpressure e limites explícitos: tamanho de frame/chunk, fila, taxa, ring buffer/scrollback, retenção e coalescing quando seguro. Preservar ordem por Session; separar saída de terminal de logs estruturados; tratar pausa de UI/consumer lento sem crescimento ilimitado nem bloqueio do protocolo/control plane. Não persistir transcript bruto por padrão.
  - Teste: bursts, consumer lento, frame inválido/acima do limite e retomada mantêm limites, ordem e responsividade; descarte/truncamento é observável.
- [x] 5.1.7 Encaminhar resize do container do terminal em colunas/linhas válidas ao pseudoterminal, com debounce/coalescing e dimensões iniciais conservadoras; impedir dimensões zero ou excessivas. O emulator recebe a mesma geometria. Resize não reinicia Agent/Session nem cria outro Process.
  - Teste: resize repetido/coalescido muda dimensões do processo interativo; valores inválidos são rejeitados e nenhum Process adicional nasce.
- [x] 5.1.8 Definir lifecycle e corridas: anexar somente a Session `ACTIVE`; iniciar/limpar listeners e subscriptions uma vez; ao stop/restart/exit/crash/Agent removal/shutdown, fechar canais, cancelar tarefas, invalidar callbacks antigos e destruir recursos ConPTY/emulator sem interromper cleanup do Process Manager. Terminais não iniciam Processes extras; Session e Process seguem S4/S5 e shutdown segue drain. UI apresenta estado real e erro/remediação.
  - Teste: stop/crash/restart, desmontagem, falha IPC e shutdown durante stream limpam handles/handlers; callback de geração anterior é ignorado; nenhum órfão.
- [x] 5.1.9 Segurança: vincular cada comando/evento a Agent + Session autorizados e validar ownership no Core; não expor API de shell arbitrária que contorne o adapter/políticas; respeitar permissões, diretório de trabalho e modo de interação do runtime. Validar payload/tamanho/encoding e dimensões, limitar buffers/consumidores/conexões, aplicar backpressure, redigir segredos de logs e evitar HTML injection. Fail closed após Session fechada ou vínculo inválido.
  - Teste: Agent/Session divergente, sessão expirada, input/binário/tamanho inválido, flood e tentativa de acesso cruzado são rejeitados sem escrita ou vazamento.
- [x] 5.1.10 Documentar dependências/decisões, limitações de CLI/runtime, configuração e limites operacionais; distinguir terminal emulator interativo de logs/output estruturado. Cobrir unidade/contrato, IPC/UI, integração Windows/ConPTY real, concorrência/falhas e regressão ponta a ponta de S4/S5. Testar também ausência de CLI/PTY suportado com degradação explícita para console estruturado, sem fingir terminal.

**Validação:** abrir a app em Windows; criar dois Agents suportados; iniciar CLIs reais; ver TUI/ANSI e atualizações nos respectivos cards em tempo real; digitar e redimensionar; manter handshake/NDJSON e console/logs estruturados funcionais; parar, reiniciar, matar um CLI externamente, fechar card e encerrar o Cortex; verificar estado/mensagem correta, ausência de vazamento entre cards e zero handles/processos órfãos.

**Critérios de conclusão**
- [x] Cada Card associado a Session suportada exibe e controla a sessão CLI real através do terminal emulator frontend existente, com input/output em tempo real e resize.
- [x] PTY usa ConPTY no Windows e é gerenciado pela infraestrutura/Process Manager para o Process da Session; nenhuma execução duplicada ou implementação manual de renderer ANSI.
- [x] Runtime estruturado NDJSON e APIs/buffers da S4 continuam compatíveis, cobertos por regressão; qualquer exceção tem justificativa, contrato versionado, compatibilidade e migração documentados.
- [x] Ownership, segurança, limites, backpressure, lifecycle e estados vazios/erro são observáveis e testados; dois Agents ficam isolados; encerramentos não deixam órfãos.
- [x] Fluxo real validado em Windows, documentação/ADR atualizados, S4/S5 regressam sem falha. A sessão permanece `[ ]` até todos os critérios e o Encerramento comum serem atendidos.

**Fora do escopo:** novo runtime CLI ou novos adapters completos (S7/S18); substituir o contrato `AgentRuntime`; trocar NDJSON/stream-json por terminal scraping; executar shell arbitrário fora das permissões existentes; implementar terminal emulator/rendering ANSI próprio; histórico persistente ilimitado; Task/Execution, Orchestrator, permissões/autonomia novas ou mudança do design fora do slot do terminal.

**Registro de implementação (ADR 0006; decisões confirmadas com o usuário, 2026-10-05):** a "Arquitetura pretendida" acima (o mesmo Process com PTY **e** o protocolo `stream-json`) é impossível com o Claude Code 2.1.289: `--input-format/--output-format stream-json` só existem com `-p` (headless, sem TUI) e a TUI interativa não tem canal estruturado; um segundo CLI é proibido (5.1.2). Evidência registrada e desenho compatível aprovado antes de qualquer mudança (5.1.3): **modo de interação por Agent** (`structured`, padrão, = runtime NDJSON da S4 inalterado; `terminal` = a TUI real do Claude Code num **ConPTY** no slot do terminal do card, via **@xterm/xterm** + `@xterm/addon-fit`, um Process por Session, sem console estruturado nem `send` nesse modo). Capability aditiva `interactive_terminal` (contrato v1 inalterado); ConPTY com `windows-sys` direto mantendo processo suspenso, Job Object, registro antes do resume e recovery; leitura por long-poll limitado (buffer de 1 MiB por Agent), escrita até 16 KiB, resize 20–400 × 5–200, tudo cercado pela Session atual e fail-closed. Saída com código 0 no modo terminal (ex.: `/exit`) leva o Agent a `STOPPED`; as demais, `CRASHED`. Revisão adversarial: 3 achados menores corrigidos (`.cmd/.bat` recusado no pseudoconsole, remediação por modo com o motivo da saída e drain da última tela ao sair de `READY`, ordem de fechamento nas falhas de spawn). Validação: Rust 307 testes, Vitest 241, E2E na janela real com o Claude Code (TUI no card, digitação, resize, `/exit` → `STOPPED`, kill externo → `CRASHED`, stop, shutdown sem órfãos, dois cards com entrada isolada) e regressão estruturada S2/S4/S5 (25/25). **Limitação:** o terminal tem o tamanho do slot do card do design (~43×12); a TUI funciona, mas apertada (ver ADR 0006).

**Revisão (2026-10-11, prompt "S9: Embedded Agent Terminal"; ADR 0006, "Revisão de 2026-10-11"):** o prompt descrevia esta S5.1, já concluída; a S9 do TODO (comunicação entre agentes) continua pendente. A auditoria do estado real confirmou que S7/S8 não regrediram o terminal e que o Claude Code 2.1.296 segue com `stream-json` só em `-p`. Decisões confirmadas com o usuário: trocar o modo de um Agent parado pelo `Edit` do verso do card (command novo `update_agent_config` sobre o caso de uso existente; o padrão continua `structured`); prompt `$` do mini-terminal só com o Agent vivo e o modo na linha da frente do card; tela de Session encerrada sem entrada nem cursor; o terminal **continua no slot do card** (sem modo expandido, decisão do usuário). Testes acrescentados: Agent terminal num runtime com as capacidades do Claude Code fora de Tasks/`send`/`interrupt`, bytes de terminal fora do Event Bus, `bind_execution` recusando Session terminal, stop de ConPTY inundando a saída, host e UI do `Edit`. Validação: Rust 698 (sem o binário `codex`), Vitest 358, testes reais ignorados do Claude Code (TUI, kill externo) e E2E na janela real (troca de modo, TUI no card, `/exit` → `STOPPED`, volta a estruturado, sem processos restantes). Pendências registradas no ADR: leitura do `agents.json` a cada chamada de terminal, paleta ANSI sem tokens, CSP `unsafe-inline` a confirmar.

---

# V1.5 — Orquestração

**Objetivo da V1.5:** transformar a fundação numa plataforma que recebe coordenação externa (MCP), trabalha com múltiplos runtimes, distribui Tasks a Agents existentes e configura skills, hooks e routing (Plan §55).

**Modelo na V1.5:** **Task** existe (ciclo simples `CREATED/READY/RUNNING/COMPLETED/FAILED/CANCELLED`) e é atribuída a **Agents existentes**. A **Execution** já é um conceito: cada tentativa fica na Task em uma estrutura **com os mesmos campos** de Execution (incluindo `execution_id`), para a S19 extraí-la como entidade de primeira classe sem mudar contratos externos. Event Bus em memória, persistência só de Domain State, sem journal. **Não antecipar:** Planner LLM, Graph Validator formal, Scheduler formal, Supervisor, spawning, permissões completas, Context Manager, worktrees, journal, Resource Manager completo.

## [x] Sessão 6 — MCP

**Plan:** §40, §24.8 · **Depende de:** V1.0 · **Paralela com:** S7, S10

**Objetivo:** expor o Cortex como MCP server, primeira superfície externa para agentes controlarem o sistema, sobre os **mesmos casos de uso** da UI.

**Por que existe:** agentes (ex.: Claude Code) precisam consultar e comandar o Cortex por um contrato estável; sem isso, delegação e spawning futuros não têm porta de entrada.

**Componentes afetados:** Presentation (MCP server), Cortex API (reuso), verificação de permissão básica (porta `PermissionCheck`), ponte de eventos.

**Tarefas**
- [x] 6.1 Subir o MCP server como superfície do composition root, **sem** regra de negócio própria; falha ao subir o MCP não impede o startup do Core (I-L5).
  - Teste: simular falha do MCP — o Core inicia, loga o erro e a UI continua funcional.
- [x] 6.2 Contrato de tools: nome estável, schema explícito de entrada validado, saída legível e estável, **IDs dos recursos criados** no retorno, erros estruturados.
  - Teste: entrada inválida é rejeitada pelo schema com erro acionável.
- [x] 6.3 Tools iniciais: `agents.list`, `agents.create`, `agents.get_state`, `agents.send`, `agents.interrupt` (retorna `Unsupported` explícito quando o runtime não declara `interrupt`; nunca simula). `tasks.list` entra na S8.
  - Teste: cada tool produz o mesmo efeito que o caso de uso equivalente chamado pela UI.
- [x] 6.4 Identificação do chamador: cada Session recebe uma credencial própria gerada pelo Cortex; o MCP resolve `caller = agent_id/session_id` ou `user`. Sem credencial válida a chamada é recusada.
  - Teste: chamada sem credencial, com credencial de Session fechada e com credencial válida.
- [x] 6.5 **Autorização básica** via porta `PermissionCheck` (allow/deny por tool e tipo de chamador); operações administrativas (`agents.create`) negadas por padrão a Agents; decisão registrada. O Permission System completo é da S23, que substituirá a implementação por trás da mesma porta.
  - Teste: Agent chamador não consegue `agents.create`; usuário configurado consegue; toda negação gera registro.
- [x] 6.6 Ponte de eventos: clientes MCP podem consultar o estado de Agents; notificações de `agent.state_changed` com buffer limitado por cliente.
  - Teste: cliente lento não bloqueia o Core nem outros clientes.

**Validação:** conectar um cliente MCP real (ou de teste) e executar listar → criar → obter estado → enviar → interromper em um Agent com runtime real da V1.0.

**Critérios de conclusão**
- [x] Todas as tools passam por Cortex API → Core; nenhuma lógica duplicada.
- [x] Nada administrativo sem passar por `PermissionCheck`; credenciais por Session não aparecem em logs.
- [x] Falha do MCP não derruba o Core.

**Fora do escopo:** tools de spawn/delegate/permission/context/resources/timeline (S9, S23, S24), Permission System completo, Autonomy, hooks, tasks.

**Registro de implementação (ADR 0008; decisões confirmadas com o usuário, 2026-10-07):**
- **Transporte e superfície.** MCP Streamable HTTP em `127.0.0.1` (`config.json` → `mcp: {enabled: true, port: 47821}`), só respostas JSON, sem SSE e sem dependência nova. Fica no crate `cortex-mcp` (Presentation, depende só do Application) e é iniciado pelo composition root junto do Core. Falha de bind ou de token só loga `mcp.start_failed` (I-L5).
- **Tools.** Nomes `snake_case` do prompt do usuário, no lugar dos `agents.*` (as APIs Claude/OpenAI não aceitam ponto em nome de tool): `list_projects`, `list_agents`, `get_agent_status`, `create_agent`, `start_agent`, `send_message`, `stop_agent` e `poll_agent_events`. `start_agent` e `list_projects` foram acrescentados porque `send` exige `READY` e `create` precisa de um `project_id`.
- **Divergências decididas com o usuário.**
  - **`agents.interrupt` foi para a S7**: nenhum runtime declara a capability (7.1/7.5), então hoje a tool só devolveria `Unsupported`. A validação usou `stop`.
  - **6.6 por polling com cursor** no feed de eventos de Agent do Core, um anel limitado em que publicar é O(1). Notificações MCP não foram implementadas: agentes LLM não as consomem.
- **Autenticação e permissão no Core.** `CortexApi::authenticate` aceita o token do usuário (`mcp.json`) ou a credencial da Session. A credencial é emitida a cada start e entregue ao runtime por `CORTEX_MCP_URL`/`CORTEX_MCP_TOKEN` no ambiente do processo (pipes e ConPTY). Ela só vale com a Session `OPENING`/`ACTIVE`. Os casos de uso `*_as(ctx)` passam pela porta `PermissionCheck` (`BasicPermissions`: usuário pode tudo, Agent só lê). A UI usa o mesmo caminho.
- **Registro das decisões.** Negação → `permission.denied` em `Warn`, com origem e caller. Escrita ou controle externo permitido → `permission.granted` em `Info`. Recusas de credencial são logadas no máximo uma vez a cada 10 s.
- **Revisão adversarial.** 9 achados, todos corrigidos:
  - sockets ociosos sem credencial bloqueavam o MCP: agora a conexão não autenticada mais antiga cede a vaga e o cabeçalho tem prazo de 5 s;
  - um flood sem credencial rotacionava o log: agora há o throttle;
  - ids sem limite de tamanho: agora 1–128;
  - remediação que apontava ao Agent onde fica o token;
  - cursor de eventos sem identidade de execução;
  - erro de schema sem `correlation_id`;
  - corpo truncado sem resposta, e `100-continue`;
  - testes do desktop disputando a porta;
  - docs.
- **Validação.**
  - 385 testes Rust e 21 do desktop; clippy e fmt limpos.
  - E2E na app real com o Claude Code: cliente cru com 26 verificações, e o Claude Code 2.1.289 como **cliente MCP real** executando listar → criar → obter estado → iniciar → enviar → eventos → parar.
  - Um Agent gerenciado chamou o Cortex de volta com a credencial da Session: a leitura foi permitida e `create_agent` voltou `authorization_error`, registrado.
  - Fechamento com código 0, sem órfãos, porta fechada e nenhum segredo no log.
- **Limitações.**
  - Não há tool de leitura da saída do Agent: a resposta a `send_message` só aparece na UI.
  - O Claude Code só aplica `permissions.allow` do projeto em pasta confiada.
- **Extensão: acesso remoto por OAuth 2.1 (ADR 0010, 2026-10-10; decidido com o usuário).**
  - **Origem:** o ChatGPT, ligado por um túnel do VS Code, recebia "acesso negado". Três causas: túnel privado, `Host`/`Origin` não locais e falta de OAuth.
  - **O que mudou:** o Cortex virou authorization server com discovery RFC 9728/8414, DCR, PKCE S256 e refresh com rotação. `mcp.public_url` aceita o host do túnel. O cliente aprovado age como o usuário.
  - **Aprovação:** acontece na janela, **digitando o código** que o navegador mostra; a janela nunca o exibe. A vista MCP da sidebar tem pedidos, clientes conectados e Revogar.
  - **Revisão adversarial:** 11 achados, todos corrigidos. Os principais: aprovação por clique permitia pedidos sósia; um flood despejava pedidos alheios; log de registro sem throttle; detalhes internos em rotas anônimas.
  - **Validação:** 624 testes Rust e 297 Vitest. E2E na app real com um cliente que imita o ChatGPT atrás do túnel: discovery → DCR → código errado recusado → aprovação com o código do navegador → token → tools → refresh → revogação → 401.
  - **Pendências:** a conexão com o ChatGPT de verdade depende do usuário (porta pública no VS Code, `public_url`, conector com OAuth). O teste `codex` da S7 é apagado pelo Kaspersky (falso positivo heurístico) e, no ambiente do usuário, não roda.

## [x] Sessão 7 — Runtime adapters

**Plan:** §10, §11, §23 (declarada), §47.7 · **Depende de:** S4, S5 · **Paralela com:** S6, S10

**Objetivo:** generalizar a camada de runtime para Claude Code, Codex e OpenCode sem contaminar o Core com detalhes de CLI.

**Por que existe:** o Core precisa tratar runtimes de forma uniforme; routing (S12) e orquestração (S8) dependem de capabilities e eventos normalizados.

**Componentes afetados:** `AgentRuntime` v1, adapters, registry de runtimes, capability discovery, saúde, normalização de eventos.

**Tarefas**
- [x] 7.1 Evoluir `AgentRuntime` (da S5) para **v1**: `identity`, `capabilities`, `models`, `start` (e `attach` quando houver sessões existentes), `send`, `stop`, `interrupt?`, `health`, eventos normalizados, resultado padronizado de erro e exit; `contract_version`; operação não suportada = `Unsupported` explícito.
  - Teste: suite de contrato comum executada contra o adapter falso e contra cada adapter real.
- [x] 7.2 Evento de conclusão normalizado: o adapter emite `RuntimeEvent{completed|failed, result?, cause?}` ao fim de um turno/trabalho (base para a conclusão de Tasks na S8); CLIs sem sinal de conclusão declaram a limitação na capability.
  - Teste: adapter falso emite os dois desfechos; o Core os recebe sem conhecer o CLI.
- [x] 7.3 Adapters reais de **Claude Code** e **Codex** (se instalados) e **OpenCode** opcional (ausente não é erro). Adapters só traduzem argumentos, transporte e saída; nenhuma lógica de scheduler/policy.
  - Teste: integração real por adapter quando o CLI existe; sem o CLI, o teste é marcado como ignorado com motivo.
- [x] 7.4 Estratégia de processo declarada pelo adapter (`persistent` ou `per_turn`): em `per_turn` uma Session pode usar vários Processes em sequência, cada um com o mesmo owner (a Session).
  - Teste: Session em `per_turn` roda 2 turnos sem Process remanescente entre eles.
- [x] 7.5 **Capability discovery** (estado `declared`): capacidades que o adapter diz suportar (`interactive_input`, `interrupt`, `streaming`, `git`, `file_edit`, `resume`…) e `health` com timeout que **não bloqueia** o Core; mudança publica `runtime.health_changed`.
  - Teste: health lento não trava a UI; CLI ausente retorna `unavailable` com remediação.
- [x] 7.6 Registry de runtimes (`RuntimeRegistry`) usado por `CreateAgent` para validar `runtime_id` (evolução da `RuntimeRegistryPort` criada na S3, sem segundo mecanismo).
  - Teste: runtime desconhecido rejeitado; adapter ausente não impede a inicialização do Cortex.
- [x] 7.7 Verificação automatizada de que **nenhum** código fora de adapters contém strings/flags de CLI específicas.

**Validação:** criar Agents de dois runtimes diferentes (se disponíveis) e executar o mesmo roteiro start → send → saída → stop por ambos.

**Critérios de conclusão**
- [x] Core não testa strings de CLI; um novo adapter entra implementando o contrato e passando a suite.
- [x] Capabilities refletem suporte declarado; `Unsupported` explícito; ausência de um CLI não é fatal.

**Fora do escopo:** `pause/resume/logs/models` completos e capability `confirmed` (S18/S22), session binding com Execution (S18/S19), routing, custo.

**Registro de implementação (ADR 0009; decisões confirmadas com o usuário, 2026-10-09):**

- **Decisões.**
  - Adapters: Claude Code (persistente, evoluído), **Codex `per_turn`** (`exec --json` + `resume <thread_id>`) e **OpenCode persistente via ACP** (`opencode acp`), escolhidos depois de sondar os três CLIs instalados.
  - **Contrato v2**, porque `per_turn` muda operações obrigatórias (`process_id`, `stop` e `Exited` passam a admitir "sem processo"). O adapter do Claude Code e o fake foram migrados; o resto é aditivo.
  - Sem UI nova: os outros runtimes são criados pelo MCP, e a UI só passa a mostrar nome e dica de modelo vindos do Core.
  - Tool `interrupt_agent` (classe `control`).
- **Contrato (7.1).**
  - Acréscimos: `identity`, `models` (só declaração), `health` (sem processo), `interrupt` (padrão `runtime.capability_missing`), capabilities `declared` (`interactive_terminal`, `interactive_input`, `interrupt`, `streaming`, `turn_completion`) e `process_strategy`.
  - `stop → Option<ProcessExit>` e `Exited(Option)` = "a Session acabou".
  - Erros padronizados: `runtime.capability_missing`, `runtime.turn_in_progress`, `runtime.interrupt_failed`.
  - A suite `testing::runtime_contract` evoluiu por grupo de capability e roda contra o fake (persistente, terminal, com turnos, `per_turn`) e os três adapters.
- **Conclusão (7.2):** `TurnEnded{Completed{result?} | Failed{cause}}` → `session.turn_completed` / `session.turn_failed`, só da Session atual `ACTIVE`, também no `poll_agent_events` do MCP. Nada de `BUSY`, Task ou Execution.
- **Processo (7.4):** os turnos `per_turn` são lançados pelo `ProcessPort` com o owner da Session, dentro da reserva de slot dela, em `processes.json`, e nenhum sobra entre turnos. `ProcessHandle::close_stdin` é aditivo na porta.
- **Health (7.5):** check em thread própria, limitado a 5 s, fora de locks e de casos de uso de escrita. Roda no boot e quando a listagem está velha (> 60 s); `runtime.health_changed` na mudança; CLI ausente → `unavailable` com remediação. `list_runtimes` existe no Core, no MCP e no desktop.
- **Registry (7.6):** `RuntimeRegistryPort::runtimes()`, sem segundo mecanismo. Os três adapters são sempre registrados e um CLI ausente não impede o boot.
- **7.7:** `architecture.rs` falha com executável, flag, mensagem de protocolo ou variável de CLI fora dos crates `cortex-runtime-*`. O `runtime_id` como dado é permitido e os testes ficam fora do escopo; um teste prova que a varredura detecta.
- **Revisão crítica.**
  - Concorrência: 3 achados corrigidos com teste (ordem `TurnEnded`/`Exited` no `stop` do Codex; ordem prompt/cancel no OpenCode; pedido de permissão truncado no OpenCode).
  - Arquitetura: itens 1 a 9 limpos; 3 achados corrigidos (`kind` do MCP para `runtime.turn_in_progress`, lista da 7.7 ampliada, remediação do Codex por causa).
- **Validação.**
  - Rust 503 testes (7 ignorados, CLIs reais), desktop 22, Vitest 243; fmt/clippy limpos. Testes reais opt-in de Claude Code, Codex e OpenCode passando.
  - E2E na app real pela via MCP: Claude Code 2.1.296 17/17, Codex 0.162.1 20/20 (`per_turn` sem processo entre turnos, interrupt real, `resume`) e OpenCode 1.18.33 com modelo gratuito: criar → start → send → saída → interrupt → turno seguinte → stop.
  - Regressão V1.0 na janela real 10/10: estruturado pelo diálogo e console; terminal com a TUI real no card.
  - Claude Code como cliente MCP real listando os runtimes.
  - Fechamento com código 0, sem órfãos, `processes.json` vazio e nenhum segredo no log.
- **Limitações.**
  - O auto-update standalone do Codex removeu o `codex.exe` do `PATH` durante a sessão. Ficou `unavailable` com remediação, e o roteiro passou com `runtimes.codex.executable`.
  - Os três runtimes não editam arquivos até o Permission System (V2).
  - O interrupt do Codex encerra a árvore do turno.
  - Sem seletor de runtime nem botão de interrupt na UI.
  - Capabilities `confirmed`, catálogo de modelos e `attach` ficam na S18/S22.

## [x] Sessão 8 — Orquestração básica

**Plan:** §15, §16.7, §9.3, §9.4, §55.2, §5.6 · **Depende de:** S3, S5, S7 · **Paralela com:** S6, S10

**Objetivo:** criar a entidade **Task**, um Orchestrator simples que transforma objetivo em Tasks e as entrega a **Agents existentes**, e o registro de tentativas **com os campos de Execution**.

**Por que existe:** introduz Task ≠ Agent ≠ Process e a noção de tentativa (Execution) sem o peso do Scheduler, Planner e Supervisor da V2.

**Componentes afetados:** Domain (Task, Orchestrator, tentativas), Agent Manager (estado `BUSY`), Persistence (Tasks), MCP/UI (consulta de Tasks).

**Tarefas**
- [x] 8.1 Entidade **Task**: `task_id`, `project_id`, `title`, `description`, `type`, `status`, `priority`, `dependencies` (IDs), `requirements`, `owner`, `parent_task_id?`, `assigned_agent_id?` (afinidade; **pode ser nula**), `retry_policy`, `timeout`, `result`, `attempts[]`, timestamps e `correlation_id`. Task ≠ Process; Task pode existir sem Agent. *(`timeout` ficou de fora: sem Supervisor ninguém o aplicaria; ver registro.)*
  - Teste: Task sem Agent é válida; persistência e recarga preservam todos os campos.
- [x] 8.2 Ciclo simples da Task, **dono: Orchestrator**: `CREATED→READY→RUNNING→COMPLETED|FAILED|CANCELLED`; `COMPLETED` exige `result`; `COMPLETED` e `RUNNING` exclusivos. Eventos `task.created/ready/started/completed/failed/cancelled`.
  - Teste: tabela de transições válidas e inválidas (`COMPLETED→RUNNING`); toda transição emite evento com `correlation_id`.
- [x] 8.3 **Tentativa** embutida na Task com os campos de Execution (Plan §15.2): `execution_id` (gerado), `attempt_number`, `agent_id`, `runtime_id`, `session_id`, `process_refs`, `started_at/finished_at`, `outcome`, `cause`, `failure_class`, `result_ref`. Tentativa terminada é **imutável**; **retry cria nova tentativa**, nunca reabre. *(O resultado fica em `Task.result` com o `execution_id` que o produziu, no lugar de `result_ref`.)*
  - Teste: segunda tentativa não altera a primeira; nº de tentativas ≤ `max_retries + 1`.
- [x] 8.4 Agent `BUSY` ⇔ `current_execution_id` (a tentativa ativa): estender a tabela de transições do Agent (`READY→BUSY→READY`, `BUSY→STOPPING|CRASHED|FAILED`). Agent `BUSY` não recebe segunda tentativa.
  - Teste: `Agent BUSY` sem `current_execution_id` é inválido; invariantes I-A6 e I-T2 verificadas.
- [x] 8.5 **Orchestrator simples**: `CreateObjective` cria uma Task ou pequeno conjunto informado pelo usuário (sem Planner/LLM); marca `READY` quando dependências estão `COMPLETED`; valida estrutura mínima (IDs existentes, **sem ciclos**) — essa verificação será reaproveitada pelo Graph Validator na S19. Despacho simples FIFO limitado por `max_parallel_tasks`, **apenas a Agents `READY` já existentes** (atribuído ou escolhido por regra trivial até a S12). Sem spawn.
  - Teste: dependência não concluída impede início; dois independentes rodam em paralelo até o limite; sem Agent `READY` a Task fica `READY` com motivo visível.
- [x] 8.6 Execução: Agent `READY→BUSY`, tentativa criada, comando enviado pelo adapter; evento de conclusão (7.2) leva a tentativa e a Task a `COMPLETED`/falha; Agent volta a `READY`.
  - Teste: sucesso, falha do adapter e morte do Process (tentativa `CRASHED`, Agent `CRASHED`) com o desfecho correto na Task.
- [x] 8.7 Falha e retry **decididos pelo Orchestrator** conforme `retry_policy` (teto e backoff): falha retryable cria nova tentativa (a Task **não** falha); esgotado/fatal → Task `FAILED`; dependentes diretos e transitivos ficam `FAILED(cause=dependency_failed)` (a S19 os converte em `BLOCKED`). Falhas propagadas explicitamente.
  - Teste: 1ª tentativa falha → 2ª sucede → Task `COMPLETED` com 2 tentativas; esgotar retries → Task `FAILED` sem loop.
- [x] 8.8 Cancelamento (`CancelTask`) interrompe a tentativa ativa, libera o Agent e marca `CANCELLED`.
- [x] 8.9 Persistência de Tasks e tentativas no Domain State (versão de schema); no boot, Task `RUNNING` sem Agent/Process confirmado é reconciliada para `READY` (retry seguro) conforme Plan §31.3.
  - Teste: reiniciar com Task `RUNNING` não duplica tentativa nem Process.
- [x] 8.10 Superfícies: UI com lista de Tasks (status, tentativas, motivo de espera) e MCP `tasks.list`, `tasks.create`, `tasks.status`. *(Nomes snake_case como na S6: `list_tasks`, `create_objective`, `get_task_status`, mais `cancel_task`.)*
  - Teste: tool MCP e UI mostram o mesmo estado.

**Validação:** objetivo com 3 Tasks (A → B,C) executado por 2 Agents reais ou falsos; forçar uma falha em B e observar retry, e cancelar C em outra rodada.

**Critérios de conclusão**
- [x] Task, tentativa, Agent e Process são entidades distintas com estados próprios e donos únicos.
- [x] Retry sempre cria nova tentativa; tentativas terminadas são imutáveis; histórico preservado.
- [x] Nenhum LLM em decisões determinísticas; nenhum spawn; Task sem Agent antes do routing é válida.
- [x] Reiniciar o Cortex não duplica trabalho.

**Fora do escopo:** Planner (LLM), Graph Validator formal, Scheduler formal e fila de admissão, Supervisor (timeouts e stall), routing inteligente (S12), spawning, estado `BLOCKED`/`WAITING`/`REVIEWING` da Task, review, worktrees, Execution como entidade separada (S19).

**Registro de implementação (ADR 0011; decisões confirmadas com o usuário, 2026-10-10):**

- **Decisões.** Agent `BUSY` com `current_execution_id` e vínculo da tentativa na Session (input manual e despacho nunca se misturam); **Objective** como agregado persistido (`objectives.json`, 1–10 Tasks, dependências por chave, status derivado); **1 Task = 1 turno** num Agent estruturado cujo runtime declara `turn_completion`, resultado = texto final do turno; retry padrão 1, backoff 5 s ×2 até 60 s; `orchestrator.max_parallel_tasks` (padrão 2). Superfícies: MCP + painel Orchestrator (1 Task por mensagem) + tela Tasks.
- **Core.** Dono do ciclo da Task: `Orchestrator` (domínio, determinístico; `plan_dispatch` e `wait_reason` puros). A aplicação faz só o I/O: dispatcher em thread própria acordado por eventos (sem polling), `TaskFacts` assinante do Event Bus que transforma fim de turno e saída de `BUSY` em decisões. Nenhum runtime chamado sob lock; ordem de locks inalterada.
- **Desvios do texto acima.** `timeout` fica para o Supervisor (S19): um campo sem quem o aplique seria estado simulado. `result_ref` = `Task.result` com o `execution_id`. "Bloqueio" segue o TODO: dependentes de Task que falhou ficam `FAILED(task.dependency_failed)`; dependentes de Task cancelada, `CANCELLED(task.dependency_cancelled)`. Parar o Agent cancela a tentativa sem gastar retry (decisão humana registrada, I-T6). A instrução enviada leva os resultados das dependências diretas.
- **Validação.** Rust (domínio 140, aplicação 152, infraestrutura 111, MCP 67, adapters 113, composition root incluindo `orchestration` 3 e `tasks_mcp` 4, desktop 31) e Vitest 329; fmt e clippy limpos. E2E na app real com 2 Agents Claude Code (haiku): A → B,C com B e C em paralelo; processo do Agent morto → tentativa `CRASHED` → retry `COMPLETED`; envio manual a `BUSY` recusado; cancelamento com interrupt real; objetivo pelo painel; regressão V1.0; fechamento sem órfãos e sem segredo no log. O teste `codex` da S7 não roda neste ambiente (antivírus), como antes.
- **Revisão adversarial.** Sem achado alto; 4 médios e 12 baixos corrigidos (liberação do Agent em duas fases, reconciliação leve a cada rodada, cooldown após erro, cercas de cancel/interrupt, pânico e timeout do dispatcher, rascunho do painel, contexto por projeto, Restart em `BUSY`, entre outros).
- **Pendências e dependências para a S9.** Sem Supervisor, um CLI travado mantém a Task `RUNNING` até o cancelamento (S19). `poll_agent_events` não traz o `execution_id`. A S9 (mensagens) deve transformar delegação em Task por `create_objective`/Orchestrator, sem segundo mecanismo, e respeitar o vínculo da Session (um Agent `BUSY` não recebe mensagem como input manual). A landing page (S15) ainda descreve Tasks como planejadas.

## [ ] Sessão 9 — Comunicação entre agentes

**Plan:** §19, §20, §51.4–51.6 · **Depende de:** S6, S8 · **Paralela com:** S10, S12

**Objetivo:** criar mensagens estruturadas e um fluxo de delegação/resposta **controlado pelo Cortex** (Message Bus). Agents nunca falam diretamente.

**Por que existe:** cooperação entre Agents precisa ser rastreável e limitada; delegação precisa virar Task, não conversa solta.

**Componentes afetados:** Message Bus, inbox/outbox, Orchestrator (delegação), MCP (tools de mensagem), UI (última comunicação).

**Tarefas**
- [ ] 9.1 Schema `Message` do Plan §19.2: `message_id`, `sender`, `recipient`, `task_id?`, `type` (`command|request|response|status|error`), `priority`, `payload` tipado, `timestamp`, `correlation_id`, `reply_to?`, `ttl?`, `context_refs?` (referências opacas até a S20), `dedupe_key?`.
  - Teste: payload inválido para o `type` é rejeitado.
- [ ] 9.2 Pipeline de validação e estados `CREATED→VALIDATED→QUEUED→DELIVERED→ACKED` com `REJECTED`/`EXPIRED`: remetente e destinatário válidos e do mesmo projeto; rate limit simples por remetente/janela; deduplicação por `dedupe_key`; tamanho máximo; rejeição vira registro + `message.rejected` + `error` ao remetente.
  - Teste: spam acima do limite é rejeitado e registrado; duplicata ignorada.
- [ ] 9.3 Inbox/outbox persistidos (mensagens pendentes sobrevivem a restart). Entrega somente quando o destinatário é um Agent `READY` ou `BUSY` com Session `ACTIVE`; caso contrário permanece `QUEUED` até o TTL.
  - Teste: destinatário parado recebe ao iniciar; mensagem vencida expira; restart preserva pendentes.
- [ ] 9.4 Cadeias de resposta com `reply_to`/`correlation_id` e **profundidade máxima**; sem auto-resposta ilimitada.
  - Teste: cadeia acima do limite é cortada com `error`.
- [ ] 9.5 **Delegação:** `request(delegate)` do Agent A é validada e o **Orchestrator cria uma Task filha** (`parent_task_id`, dependência, `correlation_id` herdado) para um Agent existente (sem spawn); ao concluir, `response` com referência ao resultado volta a A.
  - Teste: delegação gera Task filha rastreável; resposta correlaciona; delegação sem permissão básica é negada.
- [ ] 9.6 MCP: `messages.send`, `messages.inbox`; UI: última comunicação relevante por Agent (somente leitura).

**Validação:** dois Agents trocam `request/response`; A delega uma Task a B; provocar spam e cadeia longa e ver os limites agirem.

**Critérios de conclusão**
- [ ] Toda comunicação passa pelo Message Bus; rejeições registradas; sem loops.
- [ ] Delegação sempre produz Task filha; nenhum Agent aciona outro diretamente.

**Fora do escopo:** Context Manager e envelopes (S20), spawning (S23), roles/grupos complexos, discordância entre revisores, ordenação global.

## [x] Sessão 10 — Skills globais

**Plan:** §41 · **Depende de:** S3, S7 · **Paralela com:** S6, S8

**Objetivo:** gerenciar skills compartilhadas por Project e Agent com origem, versão e escopo explícitos.

**Por que existe:** evita copiar instruções em cada Agent e dá consistência controlada entre runtimes.

**Componentes afetados:** Skills registry, Domain State, adapters (aplicação de skills ativas), UI/CLI de gerência.

**Tarefas**
- [x] 10.1 Skill como recurso versionado: nome, origem, descrição, escopo (global/projeto/agente/runtime), versão e conteúdo referenciável; manifesto **validado** antes de habilitar.
  - Teste: manifesto inválido não habilita; persistência com `schema_version`.
- [x] 10.2 Skills locais do projeto e globais; detecção de **conflito** de nome/origem apresentada ao usuário (nunca resolvida por "último carregado").
  - Teste: duas skills com o mesmo nome em escopos distintos geram conflito explícito.
- [x] 10.3 Precedência global → projeto → agente; o mais específico refina e **nunca sobrescreve silenciosamente**.
- [x] 10.4 Habilitar/desabilitar sem apagar a definição; evento `skill.changed`.
- [x] 10.5 Aplicação: o runtime recebe **apenas skills ativas**, por referência quando o adapter permitir (capability), sem duplicar conteúdo por Agent. Skills **não concedem permissões**.
  - Teste: skill desabilitada não chega ao adapter; skill não altera permissões efetivas.

**Validação:** criar skill global e de projeto, habilitar/desabilitar, iniciar um Agent e conferir o conjunto efetivo entregue ao adapter.

**Critérios de conclusão**
- [x] Conjunto efetivo de skills é determinístico e explicável; nada sobrescrito em silêncio.
- [x] Skill não eleva privilégio.

**Fora do escopo:** marketplace/instalação remota, execução de código de skill, Context Manager, skills por Task.

**Registro de implementação (ADR 0014; decisões confirmadas com o usuário, 2026-10-15):**

- **Decisões.** Skill = pasta com `skill.json` (manifesto estrito do Cortex) + conteúdo Markdown; globais em `<data dir>/skills`, de projeto em `<raiz>/.cortex/skills`, lidas a cada uso. Conflito: escopos distintos → o mais específico é entregue e o conflito aparece (`override`); mesmo escopo, pastas distintas → nenhuma é entregue (`ambiguous`). Entrega por referência com a capability `skills`: índice nas instruções do CLI (Claude Code `--append-system-prompt`, Codex `-c developer_instructions`, OpenCode `instructions` em `OPENCODE_CONFIG_CONTENT`). Superfícies: tela Skills no desktop e `list_skills` (MCP, só leitura); habilitar só pelo desktop.
- **Core.** `skill.rs` (domínio: manifesto, escopo, precedência global < runtime < project < agent, `resolve` puro e determinístico com o motivo de cada exclusão, conflitos derivados dos Agents existentes, índice); `FileSkillSource` (infraestrutura: só arquivos regulares, sem links nem subpastas, limites de tamanho e de quantidade, fingerprint de todos os arquivos da pasta); aprovações no registro `skills` (`schema_version` 1); `set_skill_enabled` exige o fingerprint mostrado (`skill.changed_since_listed` se a pasta mudou) e publica `skill.changed`; `start_session` resolve o conjunto fora de qualquer lock e o passa em `RuntimeStartRequest::skills` (contrato v2, capability aditiva).
- **Desvios do texto acima.** A precedência ganhou o escopo `runtime` entre global e projeto. Conteúdo alterado depois de habilitado fica `changed` e não é entregue até nova aprovação (atualização explícita, Plan §41.4–41.5). Para o Claude Code ler skills fora do Project, cada pasta entregue vira `--add-dir` (leitura; edição continua negada, verificado no CLI 2.1.296): é o único acesso que uma skill acrescenta, e o fingerprint cobre tudo o que ele expõe. Fixar versão por Project fica para depois.
- **Validação.** fmt e clippy limpos; Rust: domínio 154, aplicação 165, infraestrutura 87 + 32, MCP 68, adapters 37/37/43, composition root 77 (11 suítes, inclusive `skills`), desktop 35; Vitest 387; site de docs `build` + `check`. E2E na app real com dados isolados: skill global e de projeto habilitadas pela tela; Claude Code (haiku), Codex e OpenCode (`opencode/big-pickle`) responderam, num turno real, o conteúdo das duas; skill desabilitada pela tela deixou de chegar após o restart; fingerprint obsoleto recusado; sem segredo no log nem órfão no fechamento. O teste de integração `codex` do composition root não roda neste ambiente (antivírus), como antes.
- **Revisão.** Um revisor independente: sem achado alto; 3 médios e 8 baixos corrigidos (aprovação cobrindo todos os arquivos e recusa de links nas raízes, habilitar com o fingerprint mostrado, desabilitar skill `changed` sem aprovar, orçamento do índice, limite de pastas, pasta-link reportada, separadores de linha na descrição, mescla do `OPENCODE_CONFIG_CONTENT` herdado, chave React dos conflitos, aviso de que sessões em andamento mantêm o conjunto, doc comment fora do lugar).
- **Limitações.** O runtime lê o conteúdo depois da conferência do início da sessão (uma edição nesse intervalo chega até o próximo início; no Codex, a cada turno da sessão). Pastas de skill sem subpastas por enquanto.

## [x] Sessão 11 — Hooks e behaviors

**Plan:** §42, §43 · **Depende de:** S5 (Event Bus), S8, S10 · **Paralela com:** S9, S12, S13

**Objetivo:** adicionar extensões determinísticas ao lifecycle e políticas comportamentais configuráveis, sem lógica crítica em prompts.

**Por que existe:** dá ao usuário controle de comportamento (retry, ociosidade, review) por configuração tipada, não por código embutido.

**Componentes afetados:** Hooks Engine (assinante do Event Bus), Behaviors (configuração), Orchestrator/Agent Manager (leitura de behaviors).

**Tarefas**
- [x] 11.1 Hook: `name`, `scope`, `enabled`, `trigger` (evento do catálogo: `agent.created`, `agent.ready`, `agent.failed`, `agent.crashed`, `task.started`, `task.completed`, `task.failed`), `filter`, `order`, `action` **tipada** (notificar, enviar mensagem, criar Task) e `timeout`.
  - Teste: hooks do mesmo trigger executam na ordem; filtro por payload.
- [x] 11.2 Execução previsível com **guarda de recursão** (profundidade e origem do hook no evento), registro de duração/resultado (`hook.executed/failed`); falha de hook nunca derruba o publisher.
  - Teste: hook que dispara o próprio trigger não entra em laço.
- [x] 11.3 Behaviors como **política configurável tipada** (nunca código arbitrário): retry (`max_retries`, backoff, classes), review exigido, ociosidade (tempo para liberar o Process de um Agent `READY` ocioso), roteamento padrão; ativação por projeto/Agent; precedência determinística entre regras conflitantes.
  - Teste: regra mais específica vence de forma determinística; behavior de retry altera a `retry_policy` efetiva da S8.
- [x] 11.4 Behaviors e hooks **não contornam permissões críticas** nem concedem privilégio.
  - Teste: behavior tentando liberar `git.force_push` é ignorado e registrado.
- [x] 11.5 Liberação por ociosidade: Agent `READY` ocioso além do limite tem Process/Session encerrados (Agent segue existindo, `STOPPED`), liberando o slot da S5.
  - Teste: slot volta ao pool; novo start funciona.

**Validação:** configurar um hook de notificação em `task.completed` e um behavior de ociosidade; observar execução, duração registrada e liberação de slot.

**Critérios de conclusão**
- [x] Sem recursão; execução previsível e auditável; falha isolada.
- [x] Behaviors são dados tipados, não código; não contornam permissões.

**Fora do escopo:** hooks executando comandos arbitrários sem política, behaviors de isolamento/loop/autonomia (S21–S23), UI avançada de edição.

**Registro de implementação (ADR 0016; decisões confirmadas com o usuário, 2026-10-17):**

- **Decisões.** `hooks.json` e `behaviors.json` no data dir, lidos no boot, cada entrada validada sozinha (inválida = registrada e ignorada, nunca impede o boot); review tipado e resolvido, mas **não aplicado** até a S19 (`REVIEWING`); a cadeia de hooks é persistida na Task (`origin`, aditivo) e vai como `hook_origin` nos eventos `task.*`; as ações rodam como o chamador `hook` do `PermissionCheck` existente (lê, `send_to_agent`, `create_objective`; nunca controle nem `create_agent`), com texto estático.
- **Core.** Domínio: `hook.rs` (definição, gatilhos do TODO, filtro tipado, ordem `(order, name)`, guarda de recursão: hook já na cadeia → `hook.recursion_blocked`, cadeia de 3 → `hook.depth_exceeded`) e `behavior.rs` (retry com `retry_on`, review, idle, routing; precedência campo a campo padrão < global < projeto < agent; conflito no mesmo nível = nenhum vale, registrado; `permissions` só registrado). Application: Hooks Engine (assinante só enfileira, fila de 64 só com o Core `READY`; um worker; notify no lugar; mensagem e Task em thread própria com timeout, ação vencida registrada com desfecho desconhecido e limite de 4 abandonadas; `hook.executed`/`hook.failed`) e monitor de ociosidade (dorme até o próximo prazo; `request_stop_if` + reivindicação na Session, que cerca input, turno, tentativa e terminal; depois `close_session`). Retry efetiva resolvida em `create_objective`; preferência de runtime na regra trivial do dispatcher. Hooks e monitor seguem as fases do Core como o dispatcher.
- **Desvios do texto acima.** Gatilhos: a lista do TODO, não a do Plan §42.3 (`agent.started`, `worktree.created` e `permission.requested` não estão no catálogo). Todo hook é não bloqueante (sem `on_error: block`) e não há ação de comando. Review: declarado, não aplicado (decisão do usuário). Roteamento: só a preferência de runtime por tipo de Task; o modo `manual/policy/auto` fica com a S12. A marca de origem vai no payload e na Task, porque `causation_id` é da V2. Mudanças de behavior não geram `behavior.changed`: os arquivos são lidos só no boot, e a auditoria é o registro do boot.
- **Validação.** fmt dos arquivos da sessão e clippy limpos (o `fmt --check` do workspace acusa só arquivos de outras sessões já no HEAD: `runtimes.rs`, `setup.rs` e os três adapters). `cargo test --workspace --exclude cortex-desktop` verde: domínio 191, aplicação 212 (3 repetições estáveis), infraestrutura 109 + 32, MCP 68, adapters 41/40/48 e composition root com a nova suíte `hooks` (2; o real fica `#[ignore]`). `cargo check -p cortex-desktop` OK. Real, pelo composition root com Claude Code (haiku): uma Task concluída disparou o hook de notificação em `task.completed` (duração registrada), o Agent ficou 60 s ocioso e foi liberado (`agent.idle_released`, `claude.exe` encerrado), e com `max_active_processes: 1` o slot voltou e outro Agent iniciou. Regressão V1.0 com o runtime real (`tests/runtime.rs --ignored`: iniciar, responder, parar, crash externo, terminal) 4/4; nenhum `claude.exe` órfão; nenhum segredo nos logs.
- **Revisão independente.** Dois revisores (concorrência/ciclo de vida e segurança/contratos): nenhum achado alto; 2 médios e 6 baixos corrigidos (fatos de `task.*` da tentativa nomeada pelo evento; conflitos de behaviors registrados no boot; digitação contada e cercada antes de chegar ao processo; auditoria de `permissions` em qualquer formato; limite de entradas invalida só as excedentes; texto do schema MCP de `max_retries`; testes de compatibilidade com o `objectives.json` da S8 e do Agent removido).
- **Telas somente leitura (pedido do usuário após o fechamento).** Hooks e Behaviours deixaram de ser placeholders na barra lateral, no padrão da tela Skills: definições, entradas inválidas com o motivo, execuções recentes dos hooks (atualizadas pelos eventos `hook.*`), permissões ignoradas, conflitos e valores efetivos por Agent com a origem de cada um. Core `list_hooks`/`list_behaviors`, comandos Tauri de mesmo nome. Validação: aplicação 215, host do desktop 39, Vitest 423, `npm run build`, clippy limpo e as duas telas conferidas no app real com dados de exemplo.
- **Limitações.** Hooks e behaviors valem a partir do restart (sem recarga). Uma ação vencida não é cancelada: termina sozinha, e o resultado vai só para o log. Um crash assíncrono depois de uma mensagem enviada por hook não é atribuído à cadeia (não há laço possível: o hook mandaria mensagem a um Agent parado). `notify` publica evento e log, e a tela Hooks mostra a notificação nas execuções recentes (só as últimas 50, em memória). O teste real de ociosidade leva cerca de 75 s (mínimo de 60 s do behavior).

## [ ] Sessão 12 — Routing

**Plan:** §22 (modos, fluxo, decisão, fallback), §5.6 · **Depende de:** S7, S8 · **Paralela com:** S9–S11, S13

**Objetivo:** camada de seleção de runtime/Agent com modos `manual` e `policy` (e `auto` determinístico) e **decisão auditável**.

**Por que existe:** separa **quem executa** (Router) de **quando** (Scheduler da S19) e de **o que** (Task); evita escolhas implícitas no Orchestrator.

**Componentes afetados:** Router, regras de policy básicas, Orchestrator (consome a decisão), UI (decisão visível).

**Tarefas**
- [ ] 12.1 Interface `Router.decide(task, candidatos) → RoutingDecision{selected, fallbacks[], exclusions[], reasons[]}`. O Router **devolve decisão**: não inicia processo, não reserva recurso, não agenda.
  - Teste: Router não tem dependência de Process Manager (teste de arquitetura).
- [ ] 12.2 Pipeline: filtrar por disponibilidade/health → capabilities exigidas (`declared`) → policy → preferências. **Filtros duros antes de qualquer heurística.**
  - Teste: runtime não instalado ou sem capability exigida é excluído com motivo.
- [ ] 12.3 Modos: `manual` respeita a escolha do usuário (valida e explica se impossível); `policy` aplica regras explícitas `allow/deny/prefer` por prioridade com desempate determinístico; `auto` usa heurística **determinística** (tipo, risco, carga) com ordem estável — sem aleatoriedade sem seed. O desempate por LLM fica para a S22.
  - Teste: mesmas entradas → mesma decisão; conflito de regras resolvido de forma determinística com a regra vencedora registrada.
- [ ] 12.4 Fallback: lista ordenada e **sem ciclos** entre runtimes; o Orchestrator (S8) usa `fallbacks` ao criar a nova tentativa após falha.
  - Teste: configuração com ciclo de fallback é rejeitada; falha do selecionado usa o primeiro fallback elegível.
- [ ] 12.5 Auditoria: toda decisão registra candidatos, exclusões com motivo, regra decisora, seleção e fallbacks; referência (`routing_decision_ref`) gravada na tentativa da Task; evento `routing.decision`. Nenhuma afirmação de custo sem telemetria.
  - Teste: decisão persistida e visível na UI da Task.

**Validação:** três Tasks de tipos diferentes com runtimes distintos disponíveis/indisponíveis nos três modos; ler as decisões registradas.

**Critérios de conclusão**
- [ ] Nunca roteia para capability inexistente; toda decisão é explicável.
- [ ] Router não inicia nem agenda nada; fallback sem loop.

**Fora do escopo:** Capability Registry `confirmed/degraded`, Policy Engine completo, desempate por LLM, histórico de desempenho (S22), Scheduler.

## [ ] Sessão 13 — CLI

**Plan:** §39 · **Depende de:** S3, S5, S7, S8 · **Paralela com:** S9–S12

**Objetivo:** CLI `cortex` funcional para administrar o Cortex sem a UI, como camada fina sobre os mesmos casos de uso.

**Por que existe:** automação, scripts e diagnóstico fora da UI, sem criar uma segunda fonte de verdade.

**Componentes afetados:** Presentation (CLI), Cortex API, saída humana/JSON.

**Tarefas**
- [ ] 13.1 **Decisão registrada** (Plan §39.4): como a CLI alcança o Core — canal local com a instância em execução **ou** Core headless sobre o mesmo diretório de dados — garantindo que nunca existam duas fontes de verdade nem dois donos dos mesmos processos (respeitando a trava de instância da S1).
  - Teste: CLI com a app aberta e com a app fechada produz o mesmo estado; não inicia segundo dono dos Processes.
- [ ] 13.2 Comandos: `cortex project list|create|select`, `cortex agent list|create|start|stop|restart|show`, `cortex task list|create|run|status|cancel`, `cortex runtime list`, `cortex status`, `cortex doctor` (checagem de ambiente básica: executáveis dos runtimes, config, diretório de dados, Git; o diagnóstico completo é da S17).
  - Teste: cada comando chama o caso de uso correspondente (sem lógica duplicada); `start` repetido é idempotente.
- [ ] 13.3 Contrato: saída humana e `--json` (ou equivalente), códigos de saída documentados (sucesso, uso, integração, interna, ação requerida), erros em stderr e dados em stdout, **sem segredos**, sem bypass do `PermissionCheck`.
  - Teste: golden tests de saída JSON; código de saída por categoria de erro.

**Validação:** roteiro completo pela CLI: criar projeto/Agent, iniciar, criar e rodar Task, cancelar, ler `status`.

**Critérios de conclusão**
- [ ] Nenhum comando contém regra de Core; UI e CLI mostram o mesmo estado.
- [ ] Saída JSON estável e códigos de saída consistentes.

**Fora do escopo:** comandos de spawn/permissões/timeline/recursos (S23–S24), TUI, shell interativo.

## [ ] Sessão 14 — Documentação e instalação

**Plan:** §0.4, §47, §32 (futuro) · **Depende de:** S1–S13 · **Paralela com:** —

**Objetivo:** tornar o Cortex instalável e explicável em outra máquina sem depender do conhecimento do autor.

**Por que existe:** valida que o produto roda fora do ambiente de desenvolvimento e registra a V1.5 como estado real documentado.

**Componentes afetados:** documentação de usuário/técnica; nenhum componente de domínio.

**Tarefas**
- [ ] 14.1 Pré-requisitos, instalação, configuração inicial, descoberta de runtimes, atualização e desinstalação/limpeza (cada passo executado em máquina limpa ou VM).
- [ ] 14.2 Troubleshooting com verificação concreta por problema: PATH ausente, runtime não encontrado, processo encerrando imediatamente, permissões, onde ficam os logs.
- [ ] 14.3 Documentar o que está **implementado** (entidades Agent/Task/Execution-tentativa/Session/Process, MCP, CLI, skills, hooks, routing) e o que é roadmap, com links para o `Plan.md`.
- [ ] 14.4 Conferência: seguir a documentação do zero numa máquina limpa e corrigir qualquer passo que falhe.

**Validação:** uma pessoa (ou agente) sem contexto instala e roda o roteiro da V1.0 só com a documentação.

**Critérios de conclusão**
- [ ] Cada problema documentado aponta uma verificação concreta; docs refletem o estado real.

**Fora do escopo:** documentação de recursos V2, landing page, tutorial de arquitetura interna.

**Registro de implementação (2026-10-13, parcial: a sessão continua `[ ]`).** Antecipado por pedido do usuário junto com a janela sem moldura no Windows ([ADR 0012](../docs/adr/0012-janela-sem-moldura-e-instalador.md)).
- Feito: `README.md`, `docs/installation.md` (pré-requisitos, instalador, configuração, variáveis, dados e logs, CLIs e autenticação, troubleshooting com verificação concreta, desinstalação sem perder dados), `docs/development.md`, `docs/user-guide.md` e `docs/release.md`. Todos auditados contra o código por um verificador adversarial, com os links internos checados.
- Feito: primeiro instalador `Cortex_0.1.0_x64-setup.exe` (NSIS por usuário, sem assinatura) via `npm run installer`. Artefato, hash, script NSIS gerado e binário empacotado validados (janela 30/30, fluxo de agente real 8/8).
- Feito: site oficial `apps/docs` gerado de `README.md` e `docs/*.md` ([ADR 0013](../docs/adr/0013-site-de-documentacao.md)), com busca, `docs/reference.md` (comandos, 14 ferramentas MCP e ações da interface, guardada pelo teste `tools::reference_docs`) e `docs/releases.md`. O serviço `docs` está no `vercel.json` (sem publicar), e a landing linka `/docs/` (pendência da S15 resolvida).
- Falta para fechar: 14.1 e 14.4 numa máquina limpa (instalar, abrir, atualizar e desinstalar só com a documentação), validação que o usuário vai fazer; atualizar os docs quando S9–S13 mudarem o produto (S14 depende de S1–S13).

**Registro de implementação (2026-10-16, instalador 0.2.0 do beta; a sessão continua `[ ]`).** Pedido do usuário fora da ordem do TODO ([ADR 0015](../docs/adr/0015-instalador-beta-e-configuracao-de-agentes.md); decisões confirmadas com o usuário: configuração dos CLIs na primeira execução, versão 0.2.0, migração e deploy no CortexBETA com upload do `.exe` feito pelo usuário, commit em branch sem push).
- Feito: tela **Runtimes**, aberta sozinha na primeira execução, que verifica Claude Code, Codex e OpenCode (executável, versão, login, por comandos somente leitura) e instala os que faltam com o método oficial de cada um: winget, o instalador da OpenAI e npm. Os três vêm marcados, o que já existe é mantido, nada é instalado por cima de um caminho configurado e o login fica com cada CLI. Também: descoberta pelo `PATH` atual do registro e por pastas conhecidas (o CLI recém-instalado é achado sem reiniciar), `setup.json` e o OpenCode 2 reconhecido e recusado como versão não suportada.
- Feito: download do beta com versão, tamanho e SHA-256 vindos do servidor (migração `20261016120000_beta_installer_metadata.sql`, `beta_publish_installer`), script `installer-metadata.mjs`, workflow `.github/workflows/windows-installer.yml` e docs atualizados (installation, release, user-guide, README).
- Feito: revisão independente com 8 achados, todos corrigidos (ADR 0015, "Revisão independente"). No CortexBETA: migração aplicada, Edge Function `beta` v18 publicada e 132 testes SQL passando. Instalador final `Cortex_0.2.0_x64-setup.exe` com 3.253.976 bytes; o SHA-256 está em `docs/releases.md`.
- Feito (2026-10-17): o usuário enviou o `.exe` à raiz do bucket `beta-installers`, o conteúdo foi conferido contra o build e a 0.2.0 foi publicada com `beta_publish_installer`.
- Falta: publicar a landing atualizada (o painel de download só aparece depois disso); a instalação real dos três CLIs numa máquina limpa (os testes usam comandos falsos e `cmd.exe`), além do 14.1/14.4 acima; o primeiro run do workflow de CI (só roda depois do push); assinatura de código (não há certificado).

## [ ] Sessão 15 — Landing page

**Plan:** §1 · **Depende de:** S14 · **Paralela com:** —

**Objetivo:** apresentação pública clara do produto e da arquitetura, sem promessas não implementadas.

**Por que existe:** comunicação factual do que o Cortex é, separando implementado de roadmap.

**Componentes afetados:** site/landing; sem impacto no Core.

**Tarefas**
- [ ] 15.1 Texto factual: o que é o Cortex (control plane, não lançador de terminais) e fluxo usuário → Cortex → Agent → resultado.
- [ ] 15.2 Seção "implementado × roadmap" gerada a partir das sessões concluídas; sem números ou promessas não verificáveis.
- [ ] 15.3 Links para documentação e instalação (S14); identidade visual consistente, legibilidade e responsividade básica.
- [ ] 15.4 Revisão das afirmações contra o estado real do produto (cada afirmação tem prova no repositório).

**Validação:** revisão linha a linha das afirmações; teste em larguras de tela comuns.

**Critérios de conclusão**
- [ ] Todas as afirmações são verificáveis; implementado × roadmap distinguidos.

**Fora do escopo:** novas funcionalidades, métricas inventadas, simulações de recursos inexistentes.

**Registro de implementação (antecipada, 2026-10-07):** por prioridade do usuário, uma primeira versão foi feita antes das dependências (ADR 0007): `apps/landing`, estática, só com âncoras internas. Cobre 15.1 e 15.2 para o estado atual do produto; a 15.4 foi conferida contra um levantamento de evidências do repositório (a revisão independente linha a linha não foi concluída); **15.3 segue pendente** (links para documentação e instalação, que dependem da S14). A sessão permanece `[ ]`; ao fechá-la, atualizar a página com o estado então vigente.

## Fim da V1.5

Concluídas S6–S15, o Cortex tem MCP, múltiplos runtimes, Tasks simples com tentativas, mensagens, skills, hooks/behaviors, routing básico, CLI, docs e landing. Estados de Agent/Task/Process ainda não têm a formalização e as garantias fortes da V2.

---

# V2 — Control Plane Multiagente

**Objetivo da V2:** transformar o Cortex num control plane robusto para execução, coordenação, recuperação, isolamento, autonomia e observabilidade de Agents (Plan §56).

### Princípios inegociáveis
- O Core é predominantemente determinístico. **LLM aconselha; Cortex Core decide e executa** (Planner, desempate do Router e síntese de contexto são os únicos pontos com LLM, sempre com saída validada).
- Mais Agents cadastrados não significa mais Processes ativos.
- Falhas de um Agent não derrubam o Cortex.
- Estado importante sobrevive a reinicialização.
- Recursos têm limites explícitos e são controlados **por Execution**.
- Spawning é controlado pelo Cortex e vira **Task filha**, nunca criação livre.
- Comunicação entre Agents por contratos observáveis.
- O sistema explica o que aconteceu, **por Task e por Execution**.
- LLM não substitui scheduler, lock, permission, retry ou resource accounting.

## [ ] Sessão 16 — Core de processos, recursos, estados e eventos

**Plan:** §9, §12, §13, §18 · **Depende de:** V1.0 + V1.5 (evolui S5, S7, S8 — não recria) · **Paralela com:** —

**Objetivo:** formalizar o núcleo operacional determinístico: Process Manager completo, Resource Manager com admission control, máquinas de estado formais de Agent/Process/Session e Event Bus V2.

**Por que existe:** Scheduler, Supervisor, Recovery e Execution (S17–S19) só são seguros se processos, recursos, estados e eventos já tiverem garantias fortes.

**Componentes afetados:** Process Manager, Resource Manager (substitui a reserva simples da S5), Agent Manager (máquinas Agent/Session), Event Bus, `ResourceProbePort`.

**Tarefas**
- [ ] 16.1 **Process Manager formal** (único criador de processos; teste de arquitetura impede chamadas diretas ao SO em outros módulos): registro `process_id → {owner(session_id), execution_id? (binding), resource_ref, pid, start_time, state, tree_ref}`; identidade = `process_id` + PID + `start_time` + marker; PID reutilizado nunca é tocado; snapshots seguros; encerramento em duas fases com timeout; o Process Manager não conhece Tasks nem políticas.
  - Teste: PID reutilizado não é morto; árvore inteira encerrada; Process sem owner é detectado como órfão.
- [ ] 16.2 **Process Lifecycle formal** (Plan §9.5): `CREATED→STARTING→RUNNING→STOPPING→EXITED|CRASHED|KILLED` + `LOST`; distinção `EXITED` (pedido) × `CRASHED` (inesperado) × `KILLED` (forçado); eventos `process.*`; morte de Process **não altera** Agent/Session/Execution/Task diretamente — apenas emite fato.
  - Teste: tabela completa de transições (válidas/ inválidas); `EXITED→RUNNING` rejeitada; novo lançamento = novo `process_id`.
- [ ] 16.3 **Agent Lifecycle e Session formais** (Plan §9.2, §9.6): todos os estados e transições, incluindo `STOPPING`, `FAILED` × `CRASHED` e `BLOCKED`; Session `OPENING/ACTIVE/CLOSING/CLOSED/LOST`; donos únicos (Agent Manager). Componente de **tradução de fatos** (Plan §9.7): `process.crashed → session.lost → agent.crashed`, sem escrita cruzada entre máquinas. **Não existe `COMPLETED` no Agent.** (Task e Execution formais entram na S19.)
  - Teste: tabela-orientada para todo par `from×to`; `Agent BUSY` sem `current_execution_id` rejeitado; cadeia Process→Session→Agent verificada.
- [ ] 16.4 **Resource Manager** (substitui a reserva da S5): limites configuráveis (`max_active_processes`, `max_concurrent_agents`, `max_parallel_tasks`, thresholds soft/hard); `request(resource_request{owner_ref, class, priority}) → reserved(token) | queued(position) | denied(reason)` e `release(token)`; reserva **transacional** (slot de Process + slot de concorrência, ou nada) com owner e TTL; `owner_ref` aceita `session` agora e `execution` na S19 (sem mudar o contrato); fila por prioridade com aging; migração das reservas da S5.
  - Teste: reserva parcial nunca fica pendente; liberação em sucesso **e** falha; TTL expira reserva órfã; fila respeita prioridade e não gera starvation (cenário com aging).
- [ ] 16.5 Métricas via `ResourceProbePort` (CPU/RAM de máquina e por Process quando o SO fornece); **métrica ausente = desconhecida, nunca zero**; eventos `resource.limit_reached/available/pressure`; Agents `READY` sem Process não consomem slot.
  - Teste: probe indisponível devolve `unknown(reason)`; contagem de slots ignora Agents cadastrados.
- [ ] 16.6 **Event Bus V2** (Plan §18): catálogo registrado de eventos (valida payload e documenta; nomes `dominio.acao`), `schema_version`, `correlation_id` + `causation_id`, subscribers isolados com cleanup, **backpressure** por subscriber (fila limitada) e **coalescência** de eventos de alto volume (`agent.output`, `agent.tool_called`, `agent.file_changed`) — eventos de mudança de estado nunca são descartados; fatos, não RPC.
  - Teste: subscriber lento não atrasa os demais; fila cheia coalesce atividade mas preserva transições; evento com payload fora do catálogo é rejeitado em desenvolvimento.
- [ ] 16.7 Sem journal e sem replay nesta sessão (persistência é subscriber, entra na S17).

**Validação:** estressar 10 starts simultâneos com `max_active_processes=3`; matar processos aleatoriamente; verificar fila, reservas, estados e ausência de órfãos.

**Critérios de conclusão**
- [ ] Todo Process tem owner e `resource_ref`; nenhum Process nasce sem reserva; PID reutilizado tratado.
- [ ] Transições inválidas rejeitadas e testadas para Agent, Process e Session; `FAILED ≠ CRASHED`; sem `COMPLETED` no Agent.
- [ ] Métrica ausente ≠ zero; subscribers com defeito não derrubam publishers.
- [ ] Invariantes I-A1–A6, I-R1–R7, I-C5–C6 (Plan §60) cobertas por teste.

**Fora do escopo:** Task/Execution formais, Scheduler, Supervisor, journal/replay/retenção (S17), recovery completo, Permission System, dashboard (S24).

## [ ] Sessão 17 — Persistência, Crash Recovery e Diagnostics

**Plan:** §30, §31, §32 · **Depende de:** S16 · **Paralela com:** —

**Objetivo:** fazer o Cortex sobreviver a reinícios: persistência em três categorias, framework de recovery **camada a camada** (entregando Process → Session → Agent → Resources) e diagnóstico acionável.

**Por que existe:** recovery só é correto se for reconciliação idempotente por camada; esta sessão cria o framework e as primeiras camadas, e as sessões S19 e S21 acrescentam as demais **junto das entidades que reconciliam**.

**Componentes afetados:** Persistence (Domain State, Execution History, Journal), Recovery (framework + reconcilers), Diagnostics, Event Bus (journal como subscriber).

**Tarefas**
- [ ] 17.1 Separar **Durable Domain State** (estado atual: Projects, Agents, Tasks, Sessions, políticas, mensagens pendentes…), **Execution History** (repositório append-only; criado aqui, preenchido na S19; recebe a migração das tentativas embutidas da S8) e **Event Journal** (Plan §30.2). Estado volátil (PID, handles, buffers) não é persistido, salvo `pid + start_time + marker` e `session_id`.
  - Teste: cada categoria tem repositório próprio; stdout completo nunca é persistido.
- [ ] 17.2 Consistência: escrita atômica, transação lógica para operações compostas, `schema_version` em todo registro, **migrações explícitas e testadas** (fixture da versão anterior), detecção de corrupção com fallback ao último snapshot válido e diagnóstico.
  - Teste: corromper snapshot → fallback + diagnóstico; migração v(N-1)→v(N) preserva dados.
- [ ] 17.3 **Intent × committed:** efeitos externos (lançar Process, criar worktree) registram intenção antes e confirmação depois, para o Recovery distinguir tentativa de fato.
  - Teste: crash simulado entre intenção e confirmação é reconciliado sem duplicar o efeito.
- [ ] 17.4 **Journal V2** como subscriber do Event Bus (publishers desacoplados): eventos relevantes append-only com correlation/causation, entrega at-least-once com dedupe por `event_id`, **retenção** por idade/volume (compactando repetitivos sem ocultar falhas), `schema_version`; snapshots periódicos do Domain State + journal incremental. **Replay só para projeções e diagnóstico**, nunca reexecuta efeitos e nunca é fonte de verdade: o Recovery funciona sem replay (sem event sourcing).
  - Teste: replay não dispara efeitos colaterais; apagar o journal não impede o recovery.
- [ ] 17.5 **Framework de Recovery:** interface `Reconciler{layer, detect, act}` executada em ordem fixa antes de aceitar comandos de execução; idempotente (rodar N vezes = 1); eventos `recovery.*` e `core.recovery_completed` com resumo; regra "a realidade vence o registro; só destruir o que se prova do Cortex". **Migrar** o recovery mínimo da S5 para este framework.
  - Teste: executar o Recovery 2× produz o mesmo estado; comando de execução antes do fim do Recovery é recusado.
- [ ] 17.6 Reconcilers entregues agora: **Process** (vivo/morto/órfão por PID+`start_time`+marker; PID alheio intocado), **Session** (`LOST` quando Process some), **Agent** (`STARTING/READY/BUSY/STOPPING` sem Session/Process confirmados → `CRASHED`), **Resources** (reconstruir accounting dos Processes confirmados e liberar reservas órfãs), **órfãos** (encerrar árvore após validar identidade). Aprovações e mensagens pendentes são mantidas e as vencidas expiradas. Os reconcilers de **Execution/Task** (S19) e **Worktrees/Locks** (S21) serão registrados no mesmo framework.
  - Teste: uma linha de teste por divergência tratada aqui (Process morto, PID reutilizado, Process órfão, reserva sem Process, Agent ativo sem Session).
- [ ] 17.7 Política de reinício pós-recovery: **sem religar tudo**; Agents ficam `STOPPED/CRASHED` aguardando o usuário (ou reinício escalonado configurável); contador de **crash loop** por janela (N crashes em T → Agent `BLOCKED` + `incident.opened`).
  - Teste: 5 crashes na janela bloqueiam o Agent e não reiniciam automaticamente.
- [ ] 17.8 **Diagnostics:** verificações (PATH, executável, versão, permissões, Git, dependências essenciais), saída acionável com comando/ação sugerida, separando *warning* de *bloqueio*; executa em segundo plano no startup e sob demanda; alimenta `cortex doctor` (S13) e a UI.
  - Teste: cada verificação com falha produz remediação específica.

**Validação:** matar o Cortex com 3 Agents ativos (um com Process sobrevivente), reabrir e conferir o resumo do recovery, estados e ausência de órfãos; corromper o snapshot e reabrir.

**Critérios de conclusão**
- [ ] Domain State, Execution History e Journal separados; escrita atômica; migrações testadas.
- [ ] Recovery idempotente, antes de comandos de execução, sem duplicatas; nenhum Agent ativo sem Process confirmado.
- [ ] Journal e replay não são necessários para o Recovery; replay não reexecuta efeitos.
- [ ] Diagnóstico acionável para cada falha de ambiente.

**Fora do escopo:** reconciliação de Execution/Task (S19) e Worktrees/Locks (S21), Supervisor, event sourcing completo, UI de timeline, retenção por política de usuário avançada.

## [ ] Sessão 18 — Runtime adapters v2 e Session binding

**Plan:** §10, §11, §23 (estado `declared`), §4.1 · **Depende de:** S7, S16, S17 · **Paralela com:** —

**Objetivo:** contrato `AgentRuntime` completo (v2) e Session binding persistido e sem ambiguidade, cobrindo as CLIs suportadas.

**Por que existe:** Execution (S19) precisa vincular-se a Agent, Session e Process sem ambiguidade e precisa saber, por capability, o que o runtime realmente consegue (pause, resume, interrupt, attach).

**Componentes afetados:** `AgentRuntime` v2, adapters, Session registry (Agent Manager), capability snapshot.

**Tarefas**
- [ ] 18.1 `AgentRuntime` v2: `start`, `stop`, `pause`, `resume`, `send`, `interrupt`, `status`, `logs`, `health`, `capabilities`, `models`, `attach`; **versionado** (`contract_version`) com negociação; cada operação não suportada devolve `Unsupported` — **nunca simula** pause/resume.
  - Teste: suite de contrato v2 roda contra todos os adapters; operação não suportada nunca retorna sucesso falso.
- [ ] 18.2 Adapters (Claude Code, Codex, OpenCode) migrados para v2: só tradução e integração específica; nenhuma lógica de scheduler/policy; saída normalizada para `agent.message/tool_called/file_changed/output` (campo `execution_id` opcional, preenchido na S19); **exit codes e causas normalizados**; detecção de mudança de versão do CLI → `runtime.capabilities_changed`.
  - Teste: mesma entrada em dois adapters produz os mesmos eventos normalizados.
- [ ] 18.3 **Session binding:** `session_id ↔ agent_id ↔ process_id(s) ↔ runtime_session_ref` sem ambiguidade; no máximo **um** Process principal ativo por Session; múltiplas Sessions do mesmo runtime em paralelo, respeitando os limites do Resource Manager; metadados mínimos persistidos para recovery (`runtime_session_ref`, Process id, `start_time`).
  - Teste: tentativa de dois Processes principais na mesma Session é recusada; metadados sobrevivem a restart.
- [ ] 18.4 Suporte a `resume`/`attach` onde o runtime permitir, exposto como capability (base de `resumed_from_execution_id` na S19); sem a capability o Core nunca tenta.
- [ ] 18.5 **Capability snapshot** por Session (o que o runtime confirmou naquela sessão), a ser copiado para a Execution na S19.

**Validação:** rodar a suite de contrato v2 em todos os adapters disponíveis; retomar uma Session com `resume` num runtime que o suporte.

**Critérios de conclusão**
- [ ] Contrato v2 versionado; `Unsupported` explícito; adapters só traduzem.
- [ ] Session binding sem ambiguidade e recuperável; Core sem strings de CLI.

**Fora do escopo:** vínculo com Execution/Task (S19), capability `confirmed` e Registry (S22), routing, custo.

## [ ] Sessão 19 — Execution, Task Graph, Planner/Validator, Scheduler e Supervisor

**Plan:** §5.6–5.7, §9.3–9.4, §14, §15, §16, §17, §31.3 (linhas de Task/Execution), §45 · **Depende de:** S8, S16, S17, S18 · **Paralela com:** —

**Objetivo:** tornar **Execution** entidade de primeira classe e construir a cadeia determinística de coordenação: `Objective → Planner → Proposed Graph → Graph Validator → Approved Graph → Orchestrator → Router → Scheduler → Execution Manager → Agent → Session → Process`, com Supervisor e retry como nova Execution.

**Por que existe:** é o coração da V2. Separar Planner, Validator, Orchestrator, Router, Scheduler e Supervisor elimina as sobreposições que quebram retry, recursos e recovery.

**Componentes afetados:** Execution Manager, Orchestrator (Task Lifecycle completo), Planner, Graph Validator, Task Graph, Scheduler, Supervisor, Resource Manager (owner passa a ser Execution), Agent Manager (`BUSY`/binding), Execution History, Recovery (reconcilers de Execution/Task).

> Ordem interna recomendada (cada passo deixa o sistema funcional): 19.1 → 19.2 → 19.3–19.4 → 19.5 → 19.6 → 19.7 → 19.8 → 19.9 → 19.10 → 19.11. Pode-se fechar em commits/PRs menores desde que a sessão só seja marcada `[x]` com todos os critérios.

**Tarefas**
- [ ] 19.1 **Entidade Execution e Execution Manager** (único dono do Execution Lifecycle, Plan §9.4/§15.2): campos `execution_id`, `task_id`, `attempt_number`, `state`, `outcome`, `cause`, `failure_class`, `agent_id`, `routing_decision_ref`, `runtime_id/model/capability_snapshot`, `session_binding` (+`resumed_from_execution_id?`), `process_refs`, `reservation_ref`, `workspace`, `context_envelope_ref?`, tempos/uso de recursos (ausente = desconhecido), `log_refs`, `result_ref`, `correlation_id/causation_id`. Estados `CREATED→QUEUED→ADMITTED→STARTING→RUNNING⇄WAITING→COMPLETED|FAILED|CRASHED|CANCELLED`. Persistida desde `CREATED` (Execution History); **imutável após terminal**.
  - Teste: tabela completa de transições; escrever em Execution terminal é rejeitado; `COMPLETED→RUNNING` inválida (nova tentativa = nova Execution).
- [ ] 19.2 **Migração das tentativas da S8** para Executions (idempotente, mesma `execution_id`), sem mudar contratos externos; Orchestrator, UI, MCP e CLI passam a ler Executions.
  - Teste: migrar 2× não duplica; Tasks da V1.5 continuam legíveis.
- [ ] 19.3 **Task Lifecycle completo** (dono: Orchestrator): `CREATED, READY, RUNNING, WAITING, REVIEWING, COMPLETED, FAILED, BLOCKED, CANCELLED`; **Task `RUNNING` ⇔ existe Execution não terminal**; `COMPLETED` exige `result`; falha de Execution **não** falha a Task (volta a `READY` se a política permitir); dependentes de Task `FAILED` definitiva ficam `BLOCKED` (substitui `FAILED(dependency_failed)` da S8).
  - Teste: tabela de transições; invariantes I-T1–T12 do Plan §60; migração de dependentes.
- [ ] 19.4 **Planner** (interface): produz *Proposed Task Graph* a partir do objetivo — fontes: decomposição manual do usuário, templates ou LLM (saída estruturada **validada**; falha do LLM → aceita decomposição manual ou nó único). Planner **não valida a si mesmo, não roteia, não agenda, não executa**. Eventos `plan.proposed`.
  - Teste: Planner com LLM falso devolvendo lixo não quebra o fluxo; Planner não importa Router/Scheduler/Process Manager.
- [ ] 19.5 **Graph Validator** (determinístico, sem LLM, autoridade final): IDs únicos e referências existentes, **sem ciclos**, campos e tipos de Task, limites (nós, profundidade, paralelismo), aviso de demanda de recursos; resultado *Approved* ou lista de violações (devolvida ao Planner por nº limitado de rodadas, ou ao usuário). Estrutura de `ValidationRule` extensível: **S22 acrescenta capability/policy; S23, permission/quota** — esta sessão implementa só as regras estruturais e de limites. Aprovação do usuário do plano configurável (obrigatória em Manual/Assisted quando o Autonomy chegar na S23; antes disso, flag de configuração). Eventos `plan.validated/rejected`.
  - Teste: grafo com ciclo, referência inexistente e excesso de nós é rejeitado; **só grafo aprovado é executado** (Orchestrator recusa grafo não aprovado).
- [ ] 19.6 **Task Graph:** DAG com dependências, execução paralela de independentes, propagação (`COMPLETED`→dependentes `READY`; `FAILED`→dependentes diretos e transitivos `BLOCKED` com causa; `CANCELLED` por escopo `task|subgraph` cancelando recursivamente a partir das folhas ativas), inclusão de nós em execução sem criar ciclo.
  - Teste: diamante A→{B,C}→D; falha de B bloqueia D; cancelar subgrafo cancela dependentes não terminais.
- [ ] 19.7 **Orchestrator completo** (coordena a Task; não escolhe Agent, não reserva recurso, não cria Process, não vigia saúde): marca `READY`, pede routing ao Router, entrega a Task ao Scheduler, consome resultados de Execution, **aplica `retry_policy` à Task** (retryable e seguro → Task `READY`, `attempts+1` → **nova Execution**, possivelmente outro Agent/runtime via fallback; esgotado/fatal → `FAILED`/`BLOCKED`), dispara Task de `review` quando a política exige (Task `REVIEWING`, requisito "revisor ≠ autor", `max_review_rounds`), declara o objetivo concluído.
  - Teste: Execution #1 `FAILED(stalled)` → Task volta a `READY` → Execution #2 com fallback → `COMPLETED`; Orchestrator não depende de Process Manager.
- [ ] 19.8 **Scheduler** (decide *quando*; não escolhe modelo, não cria Process, não usa LLM): elegibilidade (Task `READY`, dependências, retries restantes) → verificação de limites/política (limites de configuração; Policy Engine entra na S22/S23) → Execution `CREATED→QUEUED` → pedido de reserva ao Resource Manager com `owner_ref=execution` → workspace pela Isolation Policy (**padrão desta sessão: `shared` com um único escritor por workspace de projeto e `readonly` para análise/review**; a política completa é da S21) → `ADMITTED`. Fila de **Executions** `QUEUED` com prioridade, aging, desempate determinístico (prioridade efetiva → criação → ID), classes (usuário/orchestrator/retry/spawn), timeout de fila (`FAILED(admission_timeout)`), `max_parallel_tasks`/`max_concurrent_agents` respeitados; valida que a `RoutingDecision` ainda é executável e pode pedir novo routing; eventos `scheduler.decision`. Substitui o despacho simples da S8.
  - Teste: mesmo estado → mesma decisão; sem starvation (aging); reserva e start atômicos — falha de start libera a reserva; Scheduler não importa Process Manager.
- [ ] 19.9 **Execution Manager em ação** (`STARTING→RUNNING`): seleciona/ativa um Agent `READY` elegível, vincula Session (nova, ou `resume` quando permitido), Agent `READY→BUSY` com `current_execution_id`, Execution `RUNNING`, Task `RUNNING`; ao terminar: libera reserva e locks, desfaz o binding, Agent `BUSY→READY` (ou `STOPPING` se `ephemeral`, S23), Execution `COMPLETED/FAILED/CRASHED/CANCELLED`; `WAITING(waiting_on)` para input/aprovação/outro agente/lock. Eventos de atividade carregam `execution_id`. Tabela de sincronização entre máquinas do Plan §9.7 implementada como testes.
  - Teste: uma linha por cenário da tabela 9.7 (sucesso, Process morre, timeout, aprovação pendente, `stop` com Execution ativa, cancelamento da Task).
- [ ] 19.10 **Supervisor** (pergunta: "a Execution está correta?"; determinístico, orientado a eventos; age só por comandos do Core): atividade/heartbeat por Execution; timeouts de start/espera/execução; *stalled* (`T_stall` → alerta → `interrupt` → cancel → kill); confirmação de `process.crashed`/`session.lost` → Execution `CRASHED`; **classificação** (`failure_class`, `cause`) e se a Execution pode ter produzido efeitos externos (retry seguro × destrutivo; destrutivo exige workspace limpo ou confirmação); reinício de Agent com contador/backoff/teto; crash loop → Agent `BLOCKED` + `incident.opened`; reconciliação leve periódica (Execution `RUNNING` sem Session, Process sem owner). **Não decide o destino da Task.**
  - Teste: stall/timeout/crash classificados; Supervisor não altera estado de Task (teste de arquitetura); sem restart infinito.
- [ ] 19.11 **Recovery: camadas Execution e Task** no framework da S17: Execution não terminal sem Session/Process confirmados → `CRASHED(cortex_restart|process_lost)`; Task `RUNNING/WAITING` sem Execution viva → `READY` (retry seguro) ou `BLOCKED` (retry destrutivo/sem política); Execution `QUEUED/ADMITTED` com reserva e sem Process → `CANCELLED` + liberar reserva; Execution `COMPLETED` com Session/reserva ainda ativas → fechar e liberar; Agent `BUSY` sem `current_execution_id` → `READY`/`CRASHED`; accounting do Resource Manager reconstruído a partir de Executions confirmadas. Idempotente; nunca cria Execution duplicada.
  - Teste: uma linha de teste por divergência acima, executada 2× (idempotência).
- [ ] 19.12 Superfícies: UI de Task com histórico de Executions (agente, runtime, resultado, causa), ações `RetryTask` (nova Execution) e `CancelTask`; MCP/CLI `tasks.*` leem Executions.
  - Teste: retry manual cria nova Execution e preserva a anterior.

**Validação:** objetivo de 4 Tasks (diamante) com 2 Agents e `max_concurrent_agents=1`: observar fila; forçar stall na Task B (Execution #1 `FAILED`, #2 em fallback); matar o Cortex no meio e reabrir; ler o histórico por Task.

**Critérios de conclusão**
- [ ] Task, Execution, Agent, Session e Process são entidades distintas, com máquinas e donos únicos; invariantes I-T1–T12, I-A6, I-R1/R3 verificadas.
- [ ] Retry sempre cria nova Execution; Execution terminal é imutável; reserva sempre ligada à Execution e liberada em todos os caminhos.
- [ ] Nenhum grafo sem aprovação do Graph Validator é executado; ciclos recusados.
- [ ] Responsabilidades separadas e comprovadas por testes de arquitetura (Planner, Orchestrator, Router, Scheduler, Supervisor, Process Manager).
- [ ] Recovery de Execution/Task idempotente e testado.

**Fora do escopo:** regras de capability/policy/permission no Validator (S22/S23), Isolation Policy completa/worktrees/locks (S21), Context Manager (S20), Capability Registry e Policy Engine (S22), spawning/Autonomy (S23), timeline/dashboard (S24), *hedging* (Executions paralelas da mesma Task).

## [ ] Sessão 20 — Context Manager e comunicação multiagente

**Plan:** §21, §19, §20 · **Depende de:** S9, S10, S19 · **Paralela com:** S21, S22

**Objetivo:** infraestrutura para compartilhar contexto suficiente entre Agents sem despejar contexto global em cada Execution.

**Por que existe:** contexto demais custa tokens, vaza informação e degrada qualidade; contexto de menos quebra a Task. O envelope de contexto de cada Execution precisa ser mínimo, rastreável e auditável.

**Componentes afetados:** Context Manager, Message Bus (`context_refs`), Execution (`context_envelope_ref`), Planner (contexto de projeto).

**Tarefas**
- [ ] 20.1 Camadas **Global → Project → Task → Agent** com orçamento por camada; herança seletiva por relevância (não cópia integral); contexto privado por Agent não vaza.
  - Teste: orçamento excedido gera seleção/resumo, nunca cópia integral.
- [ ] 20.2 **Context Envelope** por Execution (com proveniência e timestamp) montado **antes de `STARTING`** pelo Execution Manager; referência gravada na Execution (`context_envelope_ref`) para auditoria.
  - Teste: envelope registra o que foi fornecido; mesma Task e mesmo estado → envelope equivalente.
- [ ] 20.3 Ciclo de vida do contexto: resumos quando necessário, TTL para informação transitória, **dados que são contratos exatos nunca são resumidos sem preservar o original**; resumo por LLM (opcional) com saída validada.
  - Teste: contrato exato resumido mantém referência ao original.
- [ ] 20.4 Ponte Message Bus ↔ contexto: mensagens apontam para artefatos (`context_refs` agora resolvidas) em vez de duplicá-los; logs gigantes não entram em payload; Agent pode **pedir** contexto adicional dentro das permissões (leitura cruzada de projeto **negada** por padrão).
  - Teste: payload acima do limite é rejeitado com sugestão de usar referência; pedido fora de permissão é negado.
- [ ] 20.5 Resultado de uma Task disponível como artefato referenciável para Tasks dependentes (Task Context).
- [ ] 20.6 Segurança do contexto: redaction de segredos antes de montar o envelope.

**Validação:** grafo A→B onde B recebe o resultado de A por referência; inspecionar o envelope de B e a ausência do restante.

**Critérios de conclusão**
- [ ] Contexto por referência e camadas; envelope registrado na Execution; sem cópia global.
- [ ] Contratos exatos preservados; sem segredos no contexto.

**Fora do escopo:** memória de longo prazo, busca semântica/embeddings, spawn (S23), Isolation.

## [ ] Sessão 21 — Isolamento, File Ownership, Git Worktrees e Loop Detection

**Plan:** §27 (incl. 27.0), §28, §29, §31.3–31.4 (worktrees/locks) · **Depende de:** S17, S19 · **Paralela com:** S20, S22

**Objetivo:** permitir trabalho paralelo seguro com **isolamento suficiente (não máximo)** pela Isolation Policy, e detectar Agents presos em ciclos.

**Por que existe:** paralelismo sem isolamento corrompe trabalho; isolamento máximo (worktree sempre) custa disco, I/O e merge. A política escolhe o menor isolamento seguro por Execution.

**Componentes afetados:** Isolation Policy (avaliada pelo Scheduler), File Ownership, Git Manager (worktrees), Loop Detector, Supervisor (ações de loop), Recovery (reconcilers de worktrees e locks).

**Tarefas**
- [ ] 21.1 **Isolation Policy** (Plan §27.0), avaliada pelo Scheduler na admissão: entradas = atributos da Task (`mutates_files`, `file_scope`, `risk`), irmãs paralelas, behaviors; saídas `shared | locks | worktree | readonly`. `shared` só para Task exclusiva ou somente leitura; `locks` para `file_scope` disjunto e baixo risco; `worktree` para risco de conflito, escopo desconhecido/amplo, longa duração, risco alto ou spawns que editam código; `readonly` para review/análise. Escolha e motivo gravados na Execution (`workspace`) e na timeline; **pode escalar** (`locks→worktree`) ao detectar conflito, **nunca rebaixar silenciosamente**; projeto sem Git só aceita `shared/locks/readonly`. **Worktree não é obrigatória.**
  - Teste: matriz de decisão (um caso por estratégia); Task simples e exclusiva **não** cria worktree; projeto sem Git nunca recebe `worktree`.
- [ ] 21.2 **File Ownership:** locks com owner = Execution, leitura compartilhada × escrita exclusiva, conflito detectado antes de editar quando possível (`file.conflict_detected`), aquisição atômica do conjunto (ou ordem global) com timeout e detecção de ciclo de espera, liberação garantida no fim da Execution ou morte do Process; Execution fica `WAITING(lock)` com timeout e então `ask-human`.
  - Teste: dois escritores no mesmo arquivo; deadlock cíclico detectado; lock liberado quando o Process morre.
- [ ] 21.3 **Git Manager / Worktrees:** worktree como **lease da Task** (`worktree_id`, `task_id`, `execution_id` corrente, `agent_id`, path, branch, `base_ref`), criada **somente** quando a política escolhe `worktree`; em retry, política decide reaproveitar (estado não suspeito) ou recriar a partir de `base_ref` preservando a anterior; **nunca remover worktree em uso**; trabalho não integrado nunca é descartado sem confirmação; review acessa a worktree do autor em `readonly`.
  - Teste: retry com worktree suspeita recria a partir de `base_ref`; remoção em uso é recusada; workspace principal permanece intacto.
- [ ] 21.4 Fluxo de integração: commit → review → **merge serializado** na ordem do grafo; conflito vira Task de `integration` com ownership exclusivo; testes pós-merge; falha gera Task de correção ou rollback por política; cleanup quando seguro.
  - Teste: duas worktrees alterando o mesmo arquivo geram Task de integração.
- [ ] 21.5 **Loop Detector:** assinatura (Task, arquivos alterados, testes, erro recorrente), contagem em janela, distinção repetição legítima × ciclo improdutivo por evidência, pausa no limite (`loop.suspected/confirmed` com assinatura, contagem, janela e ação); ações `retry` (contexto limpo/worktree limpa → nova Execution), `change-agent` (novo routing → nova Execution), `ask-human`, `abort`; **sempre há teto** (não alterna indefinidamente).
  - Teste: edit→test→fail repetido 5× confirma loop; ação `change-agent` cria Execution #2 e cancela a #1.
- [ ] 21.6 **Recovery: camadas Worktrees e Locks** no framework da S17: Execution `RUNNING` com **worktree ausente** → `CRASHED(workspace_lost)` e Task `BLOCKED`; lock sem dono vivo → liberar; worktree sem Task/Execution ativa → se há trabalho não integrado, preservar e notificar; se limpa e integrada, limpar; em dúvida, perguntar.
  - Teste: uma linha de teste por divergência acima, executada 2×.
- [ ] 21.7 Integração com o Scheduler: o padrão `shared` único-escritor da S19 passa a ser apenas um resultado possível da política.

**Validação:** grafo com duas Tasks paralelas (escopos disjuntos → `locks`; escopos amplos → `worktree`) mais uma review `readonly`; forçar conflito e loop.

**Critérios de conclusão**
- [ ] Isolamento escolhido por política e registrado; worktree usada só quando necessária; nunca removida em uso.
- [ ] Locks liberados em todos os caminhos; loops detectados por assinatura com janela e ação limitada.
- [ ] Recovery de worktrees e locks idempotente e testado.

**Fora do escopo:** novos tipos de isolamento (containers/VMs), merge automático sem política, sincronização remota (push/PR).

## [ ] Sessão 22 — Capability Registry, Router avançado e políticas

**Plan:** §22, §23, §24.2 (Policy), §16.6 (regras de validação) · **Depende de:** S12, S18, S19 · **Paralela com:** S20, S21

**Objetivo:** seleção baseada em capabilities confirmadas, políticas e disponibilidade, com decisões auditáveis; conectar essas regras ao Graph Validator e ao Scheduler.

**Por que existe:** a S12 roteava por capabilities apenas declaradas; a V2 precisa de capacidade **confirmada** em runtime e de regras determinísticas que o Validator e o Scheduler também consultem.

**Componentes afetados:** Capability Registry, Policy Engine, Router, Graph Validator (regras novas), Scheduler (consulta de policy).

**Tarefas**
- [ ] 22.1 **Capability Registry** por adapter e por Session real, com estados `declared | confirmed | degraded | unsupported | unknown`; confirmação via health/start/uso real; degradação quando a integração falha; `runtime.capabilities_changed`; **roteia apenas para `confirmed`** (ou `declared` quando configurado explicitamente).
  - Teste: capability declarada mas falha no start vira `degraded` e sai do routing.
- [ ] 22.2 **Policy Engine:** regras `allow/deny/prefer` por prioridade com escopo global/projeto/agente; conflito resolvido de forma determinística com a regra vencedora registrada (`policy.decision`); ações críticas protegidas de preferências de baixo nível.
  - Teste: conflito allow×deny entre escopos resolve sempre igual; `prefer` nunca sobrepõe `deny`.
- [ ] 22.3 **Router avançado:** filtros duros → heurística determinística (tipo, risco, carga, histórico) → opcionalmente **desempate por LLM apenas sobre o conjunto já filtrado**, com saída validada e fallback determinístico; ranking é mecanismo interno, nunca exibido como nota; fallback sem ciclos; decisão auditável (`routing.decision`).
  - Teste: LLM indisponível ou resposta inválida → desempate determinístico; Router nunca devolve candidato excluído.
- [ ] 22.4 Regras no **Graph Validator** (ponto de extensão da S19): Tasks cujos requisitos de capability não são satisfazíveis por nenhum runtime confirmado e Tasks que exigem ação proibida pela policy são rejeitadas com motivo.
  - Teste: grafo com requisito impossível é rejeitado antes da execução.
- [ ] 22.5 Scheduler consulta o Policy Engine na verificação de política da admissão.
- [ ] 22.6 UI desabilita controles conforme capabilities reais (ex.: pause, enviar entrada).

**Validação:** matar o health de um runtime e ver o Router excluí-lo com motivo; grafo com capability inexistente é recusado.

**Critérios de conclusão**
- [ ] Nunca roteia para capability inexistente/não confirmada; regra decisória sempre registrada.
- [ ] Router decide *quem*, nunca *quando*; fallback sem loop.
- [ ] Validator e Scheduler usam as mesmas regras de policy.

**Fora do escopo:** Permission System, aprovações e Autonomy (S23), custo financeiro, aprendizado automático de preferências.

## [ ] Sessão 23 — Spawning, Permissions e Autonomy Controller

**Plan:** §24, §25, §26, §60.4 · **Depende de:** S19, S20, S21, S22 · **Paralela com:** —

**Objetivo:** permitir que Agents **solicitem** trabalho adicional dentro de limites rígidos, com ações sensíveis sob permissão explícita e modos de autonomia. Todo spawn resulta numa **Task filha** executada por Executions.

**Por que existe:** coordenação multiagente sem crescimento descontrolado nem ações destrutivas implícitas.

**Componentes afetados:** Permission System, Autonomy Controller, Spawn protocol, Orchestrator (Task filha), Scheduler (admissão com quotas), Agent Manager (Agents `ephemeral`), MCP/CLI, Graph Validator (regras de permission/quota).

**Tarefas**
- [ ] 23.1 **Permission System:** escopos Global/Project/Agent/Action; permissão efetiva = a mais restritiva (um escopo específico só concede o que o superior permite); catálogo de ações sensíveis (`filesystem.delete`, `terminal.execute`, `git.push`, `git.force_push`, `deploy`, `process.kill`, `agent.spawn`, `agent.delegate`, `context.read_cross_project`…) com classificação de risco; **`git.force_push`, `deploy` e delete irreversível nunca implicitamente liberados** por behavior, hook ou skill; auditoria de cada decisão sensível. Implementação por trás da porta `PermissionCheck` da S6: MCP, CLI e UI passam pelo **mesmo enforcement no Core**.
  - Teste: tentativa de bypass via MCP/CLI falha; negação e aprovação geram registro de auditoria; skill/hook/behavior não elevam privilégio.
- [ ] 23.2 **Approvals:** pedido pendente persistido (sobrevive a restart), com expiração definida; Execution solicitante fica `WAITING(approval)` e a Task `WAITING`; expirado → Task `BLOCKED`; fail closed em dúvida.
  - Teste: restart com approval pendente mantém o pedido; expiração bloqueia, nunca libera.
- [ ] 23.3 **Autonomy Controller:** modos `Manual | Assisted | Autonomous` por escopo (o mais restritivo prevalece); troca visível e persistida (`autonomy.mode_changed`); quotas persistidas e aplicadas em **todos** os modos: `max_agents`, `max_concurrent_agents`, `max_retries`, `max_runtime`, `max_spawns`, `max_spawn_depth`, `max_parallel_tasks`, `max_messages_per_window`; Autonomous nunca é "sem limites"; ações críticas exigem confirmação em qualquer modo.
  - Teste: Autonomous respeita quotas; troca de modo persiste após restart.
- [ ] 23.4 **Protocolo de spawn** (Agent **pede**, Cortex decide): `Spawn Request{requester_agent_id, requester_execution_id, parent task_id, reason, desired role, required_capabilities, preferred_runtime?, context_refs, budget_request, correlation_id}` via MCP/Message Bus → validação e rate limit → **Policy → Resource → Capability → Permission** (approval se necessário) → Cortex cria **Task filha** (`parent_task_id`, `spawned_by_agent_id`, `spawn_depth+1`, permissões ⊆ pai, orçamento herdado do pai) com dependência no grafo → Router → Scheduler → **Execution**. Nenhum Agent cria Agent ou Process diretamente.
  - Teste: pedido sem permissão/capability/recurso é negado com `response(denied, reason, suggestion)`; negações contam no rate limit.
- [ ] 23.5 **Executor do spawn:** reutilizar Agent `READY` elegível (`spawn_agent_reuse`) ou criar Agent `ephemeral` (`origin=spawned`, `parent_agent_id`, `spawn_depth`, permissões do filho ⊆ pai); `lifecycle_policy=ephemeral` implementada no Agent Manager (`STOPPING→STOPPED→removido` quando sem Tasks vinculadas); Agents `persistent` do usuário só são reutilizados se a política permitir. Resultado volta ao solicitante por `response` com referência ao artefato.
  - Teste: Agent ephemeral é removido após a Task filha; Agent persistente do usuário não é removido.
- [ ] 23.6 **Limites e anti-explosão:** profundidade, quota por Task e por janela, `max_agents`, `max_concurrent_agents`; o filho consome o **orçamento de spawn do pai** (slots, tempo, retries), não recebe orçamento novo; admissão normal por Execution.
  - Teste: "spawn bomb" recursivo para em `max_spawn_depth`/quota; crescimento exponencial é impossível.
- [ ] 23.7 **Pai cancelado / pai morre / cleanup:** Task do pai `CANCELLED/FAILED` → Tasks filhas não terminais canceladas em cascata (configurável); Execution do pai `CRASHED` → filhas **continuam** até `orphan_grace` enquanto a Task do pai é reavaliada, e um retry do pai reencontra os resultados por `task_id`; ao fim, liberar reserva/locks, devolver cota, Agent ephemeral removido, worktree conforme política; árvore parent/child auditável (`spawn.requested/approved/denied/task_created`).
  - Teste: cascata, orphan grace e cleanup completo sem reservas/locks/Agents remanescentes.
- [ ] 23.8 Regras de **permission e quota no Graph Validator** (ponto de extensão da S19): plano que exige ação proibida ou excede quotas é rejeitado ou marcado para approval.
- [ ] 23.9 Superfícies: tools MCP `spawn.request`, `permissions.request`, `tasks.delegate`, `review.request`; UI de approvals e árvore de spawn; CLI de leitura (`cortex permissions`, quando necessário).

**Validação:** Agent em Assisted pede um revisor extra: aprovar, negar, estourar quota e testar bomba de spawn; cancelar o pai com filhos ativos.

**Critérios de conclusão**
- [ ] Spawn é pedido; o trabalho sempre é Task/Execution; permissões do filho ⊆ pai; orçamento herdado.
- [ ] Ações críticas nunca implícitas; MCP, CLI e UI sob o mesmo enforcement; auditoria completa.
- [ ] Crescimento exponencial impossível; cleanup sem resíduos.
- [ ] Modo de autonomia visível, persistido e sujeito a quotas.

**Fora do escopo:** roles de grupo complexos, marketplace de Agents, autonomia sem quotas, custo financeiro.

## [ ] Sessão 24 — Observability, Resource Dashboard e Timeline

**Plan:** §33, §34, §35, §36–38 · **Depende de:** S16–S23 · **Paralela com:** —

**Objetivo:** visibilidade operacional **centrada em Task e Execution** (não só em Agent): métricas, dashboard de recursos e timeline que explique o que aconteceu e por quê.

**Por que existe:** o sistema precisa explicar decisões (routing, scheduling, permissão, spawn, retry, recovery) e mostrar o consumo real de recursos.

**Componentes afetados:** Observability (projeções), Resource Dashboard, Timeline, Journal (S17), UI de Task/Execution, MCP (consulta).

**Tarefas**
- [ ] 24.1 **Métricas:** CPU/RAM por Process e total (quando o SO fornece), contagem de Processes, duração de Executions e Tasks, retries, falhas, spawns, espera por recurso; **sem custo financeiro sem telemetria confiável**; ausência = "indisponível".
  - Teste: coleta falhando aparece como desconhecida, nunca zero.
- [ ] 24.2 **Resource Dashboard** (centrado em Execution): consumo total e por Agent/Execution, diferenciando **Process ativo × Agent cadastrado**, fila de espera (Executions `QUEUED` com motivo), limites configurados e uso (`3/4`); atualização moderada sem "frenesi".
  - Teste: Agent `READY` sem Process aparece sem consumo; fila mostra motivo.
- [ ] 24.3 **Timeline centrada na Task:** toda atividade correlacionada por `task_id`, `execution_id`, `agent_id` e `correlation_id`; visão padrão por Task (Executions #1, #2…, decisões de routing/scheduler/permissão/spawn, retries, recovery), com eixos alternativos por Agent e por Execution; filtros por Agent/Task/tipo; localizar o erro; abrir detalhe de erro/causa; agrupar eventos repetitivos **sem ocultar falhas**; histórico por Task preservado (retenção da S17).
  - Teste: reconstruir a história de uma Task com retry e recovery a partir dos eventos; agrupamento não esconde `execution.failed`.
- [ ] 24.4 Incidentes (`incident.opened/resolved`: crash loop, stall, órfãos, pressão de recursos) listados e ligados à Task/Execution afetada.
- [ ] 24.5 Superfícies: UI (visão de Task com timeline, dashboard, árvore de spawn) e MCP `timeline.query`, `resources.snapshot`, `doctor.run`.
  - Teste: MCP e UI devolvem a mesma timeline para a mesma Task.

**Validação:** rodar um objetivo com retry e recovery e reconstruir a história inteira apenas pela timeline da Task.

**Critérios de conclusão**
- [ ] Timeline responde "o que aconteceu, com qual Execution, por quê" para qualquer Task; dashboard distingue Process ativo de Agent cadastrado.
- [ ] Nenhuma métrica inventada; eventos de falha nunca ocultados.

**Fora do escopo:** telemetria remota, alertas externos, custo financeiro sem dados, novas máquinas de estado.

## [ ] Sessão 25 — Integração completa, QA e cenário multiagente

**Plan:** §53, §60, §67.6, §68 · **Depende de:** S1–S24 · **Paralela com:** —

**Objetivo:** fechar a V2 com integração ponta a ponta, **matriz de recovery completa**, testes de falha e hardening. Os testes específicos de cada componente já existem desde suas sessões; esta sessão verifica a **composição**.

**Por que existe:** garante que as partes funcionam juntas e que as invariantes e a matriz de reconciliação do Plan valem no sistema integrado.

**Componentes afetados:** todos (sem componentes novos).

**Tarefas**
- [ ] 25.1 **Cenário E2E** (projeto descartável): objetivo → Planner → Graph Validator → grafo aprovado → Orchestrator → Router → Scheduler → Executions em **≥2 runtimes reais** (se disponíveis), mensagens entre Agents, recursos limitados (fila visível), um spawn aprovado, um conflito de arquivo, review e merge.
  - Verificação: registrar `task_id`, `execution_id`, `agent_id`, `session_id` e `process_id` e conferir a timeline completa.
- [ ] 25.2 **Falha → retry → recovery** (Plan §67.6): forçar stall/morte de Process (Execution #1 `FAILED/CRASHED`), retry com fallback (Execution #2), **matar o Cortex no meio** e reabrir; confirmar Task `COMPLETED` com Executions #1/#2/#3, nenhuma duplicada, sem órfãos.
- [ ] 25.3 **Matriz de reconciliação (Plan §31.3):** um teste automatizado por linha — Process morto, PID reutilizado, Process sobrevivente (reattach ou encerrar), Task sem Execution viva, reserva sem Process, Session/Process órfãos de Execution terminada, Process órfão com marker, Execution `COMPLETED` com recursos não liberados, Process esquecido, Agent `BUSY` sem `current_execution_id`, worktree ausente, lock sem dono vivo — cada um executado **2×** (idempotência) e combinado com os cenários de §31.4 (máquina reinicia, OOM em massa → redução de concorrência).
- [ ] 25.4 **Regressão:** V1.0 (criar Agent, iniciar runtime, ver saída, parar), MCP não quebra o startup, CLI usa o Core, persistência sobrevive a restart, worktrees não contaminam o workspace principal, permissões bloqueiam ação proibida, `Agent COMPLETED` e `IDLE/WORKING` não existem no código.
- [ ] 25.5 **Verificação das invariantes (Plan §60)** automatizadas onde possível: Execution↔Task, Agent `BUSY`⇔`current_execution_id`, reservas ligadas a Execution, um owner por Process, Execution terminal imutável, nº de Executions ≤ `max_retries+1`, Task `RUNNING`⇔Execution não terminal.
- [ ] 25.6 **Hardening:** estados sem transição definida, retries infinitos, race conditions básicas (start/stop/cancel concorrentes), concorrência de arquivos, logs com segredos, caminhos de shutdown, defaults perigosos (autonomia, quotas, permissões).
- [ ] 25.7 Checklist arquitetural final (Plan §68) executado item a item com evidência; divergências Plan↔código registradas.

**Validação:** suíte E2E executável de forma repetível; relatório com IDs do cenário e resultado de cada linha da matriz.

**Critérios de conclusão**
- [ ] Cenário E2E completo, com timeline completa por Task e zero processos órfãos.
- [ ] Todas as linhas da matriz de reconciliação testadas e idempotentes.
- [ ] Invariantes do Plan §60 verificadas; checklist do Plan §68 sem pendência crítica.
- [ ] Defaults seguros; nenhuma regressão da V1.0.

**Fora do escopo:** novas funcionalidades, otimizações sem medição, expansão futura (Plan §66).

---

# Regras globais de implementação

## Preservação do sistema
- Antes de refatorar, localizar os consumidores da API ou módulo.
- Evitar breaking changes silenciosas; migrar contratos quando uma alteração estrutural for indispensável.
- Manter compatibilidade com configurações existentes quando razoável.
- Não remover integração funcional sem substituição ou motivo explícito.

## Eficiência em Windows
- Tratar processos como recursos caros; preferir processo persistente quando o runtime permitir, em vez de processos curtos em loop.
- Reutilizar Sessions apenas quando o runtime garantir isolamento sem risco de contexto contaminado.
- Evitar watchers duplicados e polling abaixo de intervalos razoáveis; limitar buffers de logs; encerrar filhos no shutdown.
- Não depender de comandos shell encadeados desnecessários.

## Segurança
- Segredos nunca entram em logs, commits, mensagens de debug ou snapshots sem redaction.
- Ações destrutivas são classificadas; a checagem de permissão acontece no Core, não só na UI.
- MCP e CLI não bypassam o Permission System; behaviors, hooks e skills não elevam privilégio.

## Qualidade
- Código legível acima de abstrações impressionantes; tipos e contratos comunicam intenção.
- Testes cobrem comportamento; retries não curam bugs determinísticos.
- Erros preservam causa e contexto. Não chamar a sessão de pronta sem validar o caminho operacional.

## Formato de encerramento
- Resumir o que mudou em arquitetura e comportamento; registrar limitações reais e migrações/configuração; confirmar validações executadas.
- Curto: o TODO é a fonte detalhada; o relatório é confirmação.

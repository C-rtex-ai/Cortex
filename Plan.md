# Cortex — Architecture & Development Plan

> **Papel deste documento.** Este é o contrato arquitetural do Cortex. Ele descreve *o sistema*: o que é, por que existe, quais componentes possui, quais são suas fronteiras, como eles se relacionam e qual comportamento final é esperado.
> O `TODO.md` descreve *o trabalho*: as sessões de implementação, em ordem, com escopo fechado.
> Os dois juntos formam o contrato principal de desenvolvimento. Nenhum dos dois substitui o outro.

> **Leitores principais:** agentes de código (Claude Code e similares) e engenheiros que implementam o Cortex.
> **Idioma:** português. Nomes de componentes, estados, eventos e campos permanecem em inglês porque são identificadores do domínio.

---

## 0. Como ler e usar este documento

### 0.1 Este documento descreve o destino, não o estado atual

**Nada neste documento deve ser assumido como já implementado.** O Plan descreve a arquitetura-alvo. O estado real é o que está no repositório. Antes de qualquer alteração, o agente de código inspeciona o código existente e compara com o que está descrito aqui.

Consequências práticas:

- Se um componente descrito aqui já existe sob outro nome, **reutilize e adapte**; não crie um segundo.
- Se um componente descrito aqui não existe, só o crie quando a sessão atual do `TODO.md` pedir.
- Se o código existente diverge do Plan, não "corrija" a divergência por iniciativa própria: aplique a ordem de precedência da seção 64.

### 0.2 Mapa de leitura por situação

| Situação | Leia primeiro |
| --- | --- |
| Vou implementar a Sessão N do TODO | Seção 57 (sessão N), depois as seções dos componentes citados nela |
| Não sei o que é Agent, Task, Execution, Session ou Process | 4, 69 |
| Vou mexer em execução, retry ou recovery | 9, 14, 15, 17, 31 |
| Vou mexer em processos ou runtimes | 10, 11, 12, 13, 47, 60, 61 |
| Vou mexer em estados de Agent, Task, Execution ou Process | 4, 8, 9, 15, 60 |
| Vou mexer em comunicação entre agentes | 18, 19, 20, 21, 26 |
| Vou mexer em segurança ou permissões | 24, 25, 26, 44 |
| Estou em dúvida se algo é permitido | 60 (invariantes), 61 (regras), 62 (anti-patterns) |
| Terminei e quero saber se acabou | 65 (Definition of Done), 68 (checklist) |

### 0.3 Convenções de escrita usadas aqui

- **Deve / não deve** indicam regra. **Pode** indica liberdade. **Convém** indica recomendação forte, com exceção justificável.
- Pseudocódigo e interfaces são **conceituais**. Não são assinaturas finais; a linguagem e o estilo do código existente prevalecem.
- Nomes de campos e eventos são **contratos conceituais**: o nome exato pode variar, a semântica não.
- Valores numéricos (limites, intervalos, TTLs) são **defaults ilustrativos** e devem ser configuráveis. Nenhum deles é verdade absoluta.
- Onde uma escolha tecnológica não está definida, o documento descreve o **requisito** e deixa a escolha para a sessão que a exigir (ver seção 0.4).

### 0.4 Política de tecnologia

O repositório ainda não fixa, neste documento, linguagem, framework de desktop, mecanismo de persistência ou bibliotecas. Isso é deliberado.

- Se o código existente já escolheu uma tecnologia, **ela é preservada**. Trocar tecnologia exige razão técnica verificável (regra do `TODO.md`).
- Se uma sessão exigir uma escolha ainda não feita, o agente deve registrar a decisão com: **motivo**, **benefício**, **trade-off** e **impacto arquitetural**, no documento técnico apropriado do repositório.
- Requisitos que qualquer escolha deve satisfazer estão descritos nas seções de cada componente (por exemplo: a camada de persistência precisa de escrita atômica e versionamento de schema; o gerenciamento de processos precisa controlar árvores de processos no Windows).

---

## 1. Visão geral

### 1.1 O que é o Cortex

O Cortex é uma **aplicação desktop de orquestração de agentes de desenvolvimento**. Ele coordena coding agents externos (Claude Code, Codex, OpenCode, Gemini CLI e outros que venham a existir) como se fossem membros de uma equipe, sob um único painel de controle.

Mais precisamente, o Cortex é um **control plane**: uma camada que **decide, limita, observa e recupera** a execução de trabalho feito por agentes. Os agentes (e seus runtimes) são o *data plane*: é onde o trabalho acontece. O Cortex não escreve o código do usuário; ele garante que quem escreve o faça de maneira coordenada, limitada, isolada, auditável e recuperável.

### 1.2 O problema que resolve

Quem usa coding agents hoje enfrenta, tipicamente:

1. **Fragmentação.** Cada CLI tem seu próprio formato de sessão, de entrada, de saída, de permissões, de modelos. O usuário gerencia N terminais de N ferramentas.
2. **Falta de controle de recursos.** Abrir muitos agentes simultaneamente consome CPU, RAM e processos. Em desktop Windows isso degrada a máquina rapidamente.
3. **Conflito de trabalho.** Dois agentes editando a mesma árvore de arquivos se sobrescrevem, geram merges quebrados e testes instáveis.
4. **Ausência de coordenação.** Cada agente ignora os outros. Tarefas com dependência são conduzidas manualmente pelo usuário.
5. **Falhas silenciosas.** Um agente trava, entra em loop de edit-test-fail ou morre, e ninguém percebe até horas depois.
6. **Zero rastreabilidade.** Não há linha do tempo do que foi decidido, por quem, com qual permissão, usando qual runtime.
7. **Risco operacional.** Comandos destrutivos, `git push --force`, deploys e criação descontrolada de subagentes acontecem sem política explícita.

O Cortex substitui esse estado por um modelo em que o usuário pensa:

> "Tenho agentes trabalhando neste projeto."

e não:

> "Tenho quatro processos de quatro CLIs abertos em quatro terminais."

### 1.3 Público-alvo

- Desenvolvedores individuais e pequenas equipes que já usam coding agents no dia a dia e querem escalar o uso sem perder controle.
- Usuários que trabalham em **desktop Windows** com recursos limitados (laptop, não cluster).
- Pessoas que querem **delegar** objetivos maiores que uma única conversa com um único agente.
- Agentes externos que, via MCP ou CLI, precisam operar o Cortex programaticamente.

### 1.4 Control plane versus "vários terminais"

| Aspecto | Terminal multiprocess | Cortex (control plane) |
| --- | --- | --- |
| Unidade de gerência | Processo | Agente (abstração com identidade, estado, capabilities) |
| Quem decide quando iniciar | O usuário, manualmente | Scheduler + Resource Manager + Policy |
| Limite de recursos | Nenhum | Admission control, filas, limites configuráveis |
| Relação entre agentes | Nenhuma | Task Graph, Message Bus, ownership de arquivos |
| Isolamento de workspace | Nenhum | Git worktrees, locks, reservations |
| Falha de um agente | Passa despercebida | Detectada pelo Supervisor, classificada, tratada |
| Reinício do app | Perde tudo | Estado persistido e recovery |
| Diferença entre runtimes | O usuário aprende cada CLI | Runtime Adapters + capabilities |
| Auditoria | Scrollback do terminal | Event journal, timeline, correlation IDs |
| Segurança | Confiança implícita | Permission System, autonomy modes, quotas |

A diferença central: num multiplexador de terminais, **o processo é o objeto**. No Cortex, o objeto é o **trabalho** (tarefa, agente, intenção), e o processo é um **recurso caro e temporário** que o Cortex aloca quando justificável.

### 1.5 Visão futura

A visão de longo prazo é um sistema em que o usuário declara um objetivo e o Cortex:

1. decompõe em um grafo de tarefas;
2. roteia cada tarefa ao runtime/modelo mais adequado, segundo política e capabilities;
3. agenda a execução respeitando recursos;
4. isola o trabalho paralelo em worktrees;
5. permite que agentes se comuniquem e peçam ajuda por canais controlados;
6. supervisiona, detecta loops e falhas, e recupera;
7. consolida resultados com review e merge;
8. explica, em uma linha do tempo, tudo o que aconteceu.

A V1.0 prova a base (existir como app e controlar um runtime real). A V1.5 adiciona orquestração e extensibilidade. A V2 transforma o sistema em control plane com garantias fortes. O `TODO.md` detalha cada passo; a seção 54 a 56 deste documento explica o resultado de cada versão.

## 2. Objetivos

### 2.1 Objetivos funcionais

| Área | Objetivo |
| --- | --- |
| Gerenciamento de agentes | Criar, listar, configurar, iniciar, parar, reiniciar, remover agentes com identidade estável e lifecycle conhecido. |
| Execução | Iniciar e controlar runtimes reais (CLIs) como processos supervisionados, com entrada, saída, logs e encerramento seguros. |
| Coordenação | Receber objetivos, quebrá-los em tarefas, modelar dependências (DAG), agendar e delegar. |
| Recursos | Impor limites de processos, concorrência, CPU/RAM (quando disponíveis); enfileirar o excedente; nunca tratar métrica ausente como zero. |
| Comunicação | Permitir mensagens estruturadas entre agentes e entre agentes e Cortex, com correlação, prioridade e limites anti-spam. |
| Isolamento | Evitar que agentes paralelos se atropelem: ownership de arquivos, locks, reservations e git worktrees. |
| Recuperação | Sobreviver a reinício do app, morte de processo, travamento de CLI e orfandade de processos/worktrees. |
| Observabilidade | Logs, métricas, eventos, timeline de execução e decisões auditáveis (routing, permissões, spawning). |
| Extensibilidade | Adicionar runtimes, capabilities, hooks, policies, tipos de evento e integrações sem alterar o Core de forma ampla. |
| Superfícies | UI desktop, CLI e MCP server operando sobre **os mesmos serviços do Core**, sem duplicar regras de negócio. |
| Segurança | Permission System, autonomy modes, quotas e auditoria de ações sensíveis. |
| Diagnóstico | `doctor` e diagnósticos acionáveis para o ambiente (CLIs, Git, PATH, versões, permissões). |

### 2.2 Objetivos técnicos

1. **Determinismo no Core.** Scheduler, filas, locks, estados, retries, timeouts, persistência, recovery, permissions e accounting de recursos são código determinístico e testável.
2. **Abstração de runtime.** O Core nunca conhece strings, flags ou formatos de saída específicos de uma CLI.
3. **Baixo acoplamento.** Componentes se falam por contratos pequenos e por eventos; dependências são unidirecionais (seção 6).
4. **Tolerância a falhas.** Toda operação que envolve processo externo assume que ele pode falhar, travar ou desaparecer.
5. **Idempotência.** Operações de start, stop, recovery e cleanup podem ser repetidas sem efeito colateral duplicado.
6. **Eficiência no Windows.** Processos são recursos caros; polling é moderado; buffers são limitados.
7. **Evolução incremental.** O sistema cresce por sessões, sem reescritas totais. Contratos são versionados.
8. **Testabilidade.** Cada componente importante pode ser testado sem LLM e, quando possível, sem processos reais (através de portas/interfaces), mas o caminho real deve ser validado.

### 2.3 O que NÃO é objetivo

- **Não é um chatbot com abas.** O Cortex não é uma interface de conversa com múltiplos terminais embutidos.
- **Não é um novo coding agent.** O Cortex não escreve código por conta própria; orquestra quem escreve.
- **Não é uma plataforma de nuvem.** O foco é execução local em desktop. Execução remota/distribuída é possibilidade futura (seção 66), não objetivo.
- **Não é um framework genérico de agentes.** É específico para agentes de desenvolvimento de software.
- **Não é um LLM no centro.** Nenhuma decisão de recursos, locks, permissões ou retries é delegada a LLM.
- **Não substitui o Git.** Usa Git (worktrees) como mecanismo de isolamento; não reimplementa versionamento.
- **Não promete custo financeiro** quando o runtime não fornece telemetria confiável.
- **Não implementa toda a visão na V1.0.** A V1.0 é deliberadamente pequena.
- **Não é um sistema multiusuário/SaaS.** Colaboração entre pessoas é possibilidade futura.
- **Não tenta normalizar tudo.** Quando um runtime não suporta uma operação, o Cortex **declara** que não suporta; não finge.

---

## 3. Filosofia arquitetural

### 3.1 Deterministic Core

**Regra:** o Cortex Core é predominantemente determinístico. Nenhum LLM é usado para algo que código tradicional resolve de forma confiável.

**Responsabilidade exclusivamente determinística:**

- gerenciamento de processos (spawn, monitoração, término);
- filas, scheduler, prioridades, fairness;
- locks, ownership, reservations de arquivo;
- limites de concorrência e quotas;
- máquina de estados de agentes e tarefas;
- retries, timeouts, backoff;
- persistência, journal, recovery;
- permissions e policies;
- accounting de recursos;
- detecção de processo morto, órfão, travado;
- gerenciamento de worktrees;
- publicação/consumo de eventos e mensagens.

**Por quê:**

1. **Previsibilidade.** O mesmo estado e a mesma entrada produzem a mesma decisão. Isso permite testes, reprodução de bugs e confiança.
2. **Custo e latência.** Chamar um modelo para decidir "há vaga para mais um processo?" é lento, caro e errado.
3. **Segurança.** Um LLM pode ser persuadido (prompt injection, conteúdo malicioso em arquivos). Controles de segurança não podem depender de persuasão.
4. **Auditabilidade.** Uma decisão determinística tem causa rastreável (qual regra, qual limite, qual estado).

**Teste prático:** se a decisão pode ser expressa como "dado X, aplique a regra Y", é determinística. Se não for possível escrever a regra, aí talvez haja espaço para LLM — e ainda assim apenas como **conselheiro** com saída validada.

### 3.2 LLM-assisted Intelligence

LLMs entram no Cortex somente onde raciocínio agrega valor real e a decisão pode ser **validada ou revertida**:

| Uso legítimo | Por quê | Salvaguarda |
| --- | --- | --- |
| Classificar uma tarefa ambígua | Linguagem natural não tem regra fechada | Saída em enum fechado; fallback determinístico |
| Interpretar intenção do usuário | Ambiguidade semântica | Confirmação do usuário em modo Manual/Assisted |
| Planejar decomposição complexa | Requer raciocínio sobre o domínio | Plano passa por validação estrutural (DAG sem ciclos, limites, capabilities) |
| Roteamento em casos não determinísticos | Heurística insuficiente | Router aplica **filtros duros antes**; LLM só desempata entre candidatos válidos |
| Sumarização de contexto | Redução de tokens | Dados que são contratos exatos nunca são resumidos sem preservar o original |
| Revisão especializada | Julgamento sobre código | Review é uma *tarefa* executada por um agente, não uma decisão do Core |

**Regras:**

1. O LLM **aconselha**; o Core **decide e executa**.
2. A saída de um LLM usada pelo Core deve ser **estruturada e validada** antes de produzir efeito.
3. Um LLM nunca recebe a capacidade de alterar limites, permissões, quotas ou estados diretamente.
4. Se o componente LLM estiver indisponível, o Core cai em comportamento determinístico (por exemplo, roteamento manual/policy) em vez de falhar.

### 3.3 Failure isolation

A falha de um agente, runtime ou processo **não pode** derrubar o Cortex nem outros agentes.

Mecanismos:

- Cada runtime é acessado via **adapter** que captura exceções e as converte em erros estruturados.
- Cada processo tem owner, handlers e lifecycle próprios; seu fim não deixa handlers vivos.
- O **Event Bus** isola subscribers: um subscriber quebrado não impede a publicação aos demais.
- O **Supervisor** observa e reage; não executa o trabalho que supervisiona.
- Estado de um agente `CRASHED` ou `FAILED` é um estado válido e estável, não uma exceção propagada.
- Falhas são classificadas (seção 45) para que cada categoria tenha tratamento específico.

### 3.4 Resource awareness

O Cortex trata CPU, RAM, número de processos, I/O e tokens/contexto como **recursos finitos** e escassos no desktop do usuário.

- Existe distinção formal entre **agente existente** (cadastrado, com identidade e configuração) e **agente executando** (com processo vivo consumindo recursos).
- Nenhum processo é criado sem passar por **admission control**.
- Métricas ausentes são tratadas como **desconhecidas**, nunca como zero.
- Sob pressão, o sistema **enfileira, adia ou recusa** — não degrada silenciosamente a máquina do usuário.

### 3.5 Explicit state

Todo estado importante é:

1. **nomeado** (um enum/estado definido, não um booleano implícito);
2. **governado** por uma state machine com transições válidas;
3. **observável** (muda → emite evento);
4. **persistível** quando precisa sobreviver a restart.

Evitar: flags soltas (`isRunning`, `hasFinished`) que se contradizem; estados inferidos pela UI; estados que só existem "na cabeça" de um componente.

### 3.6 Event-driven architecture

Fatos relevantes viram **eventos** (`agent.started`, `task.completed`, `resource.limit_reached`...). Componentes se desacoplam consumindo eventos em vez de se chamarem diretamente para notificações.

Distinção crucial, repetida ao longo do documento:

- **Comando** = pedido para fazer algo (pode ser recusado). Ex.: "inicie o agente A".
- **Evento** = fato já ocorrido (não pode ser recusado). Ex.: "o agente A foi iniciado".
- Eventos **não substituem comandos** quando a operação exige confirmação ou resultado.

### 3.7 Capability-based design

Em vez de perguntar "este runtime é o Claude Code?", o Cortex pergunta "este runtime tem a capability `interactive_input`?". Decisões de routing, permissões e UI se baseiam em **capabilities declaradas e confirmadas**.

Isso permite:

- adicionar runtimes sem alterar o Core;
- degradar de forma explícita quando uma capability falta;
- rotear somente para quem realmente suporta o que a tarefa exige.

### 3.8 Runtime abstraction

Todos os coding agents externos são implementações diferentes de um **conceito comum** (`AgentRuntime`). Diferenças de argumentos, transporte, formato de saída e semântica de sessão ficam **dentro dos adapters**.

O Core fala apenas o contrato. Onde o contrato não puder expressar uma diferença relevante, evolui-se o contrato (versionado) ou a capability — **não** se adiciona um `if runtime == "x"` no Core.

### 3.9 User control

O usuário é sempre soberano:

- escolhe o nível de autonomia (Manual, Assisted, Autonomous);
- vê o que está rodando e por quê;
- pode parar, cancelar, aprovar, negar;
- ações críticas exigem confirmação conforme política;
- nada de comportamento oculto que o usuário não possa inspecionar.

### 3.10 Observability

"O sistema deve conseguir explicar o que aconteceu." Isso implica:

- logs estruturados com contexto de módulo e correlation ID;
- eventos persistíveis e reconstruíveis em timeline;
- decisões de routing, permissões e spawning registradas **com o motivo**;
- falhas com causa preservada;
- métricas de recurso com distinção entre "zero" e "desconhecido";
- **sem segredos** em logs (redaction obrigatória).

---

## 4. Modelo mental do Cortex

Esta seção fixa o vocabulário. **Cinco entidades de execução são conceitualmente distintas e nunca são sinônimas:** `Agent`, `Task`, `Execution`, `Runtime Session` e `Process`. A maioria dos erros de arquitetura nasce de conflá-las. O glossário definitivo (incluindo termos como *run*, *attempt* e *retry*) está na seção 69.

### 4.1 As entidades de execução

| Entidade | Em uma frase | Pergunta que responde | Duração típica | Persistida? |
| --- | --- | --- | --- | --- |
| **Agent** | Executor lógico persistente, com identidade, configuração e capabilities | *Quem pode executar?* | Longa (existe sem processo) | Sim (definição) |
| **Task** | Unidade de trabalho a realizar, com objetivo, dependências e resultado | *O que precisa ser feito?* | Até ser concluída/cancelada | Sim |
| **Execution** | Tentativa concreta de realizar uma Task, por um Agent, num contexto de recursos e isolamento | *O que aconteceu nesta tentativa?* | Uma tentativa | Sim (histórico imutável ao terminar) |
| **Runtime Session** | Conversa/execução contínua entre o Cortex e um runtime, dentro do contexto interno desse runtime | *Qual é a conexão viva com o runtime?* | Segundos a horas | Parcialmente (metadados de reconciliação) |
| **Process** | Processo do sistema operacional (PID, I/O, árvore, CPU/RAM) | *O que está consumindo a máquina?* | Efêmera | Apenas metadados de reconciliação |

#### Agent

Entidade lógica persistente. Pode executar **várias Tasks ao longo da vida**. Existe mesmo sem Session ou Process. A conclusão de uma Task **não** encerra o Agent; um Agent só deixa de existir por remoção (explícita ou por política `ephemeral`, seção 8.4).

#### Task

Trabalho a ser realizado. Nasce de um objetivo (via Planner ou manualmente), vive num Task Graph e tem ciclo de vida próprio (seção 9.3). Pode existir sem Agent atribuído. Sobrevive à falha de qualquer Agent, Session ou Process: o que falha é a **Execution**.

#### Execution

Uma tentativa de executar uma Task. Associa: a Task, o Agent executor, o runtime/modelo escolhido, a Session usada, a reserva de recursos, o workspace/isolamento, logs, duração, resultado e causa de falha. **Retry cria uma nova Execution** (não "o mesmo processo tentando de novo"). Execuções terminadas são imutáveis.

```text
Task: implementar autenticação
  Execution #1  Agent backend-01  Runtime Claude Code  → FAILED  (timeout)
  Execution #2  Agent backend-02  Runtime Codex        → COMPLETED
Task → COMPLETED       backend-01 e backend-02 continuam existindo (READY)
```

#### Runtime Session

Definição única (valem para todo o documento):

- **O que é:** o vínculo lógico, aberto pelo Runtime Adapter, entre o Cortex e *uma conversa/contexto interno de um runtime*. É por ela que passam `send`, `interrupt`, `logs` e `events`.
- **Quem cria / encerra:** o Agent Manager, por meio do `AgentRuntime.start/attach` do adapter; é encerrada por `stop`, por término do Process ou por política.
- **A quem pertence:** ao **Agent** (um Agent tem no máximo uma Session ativa). Uma **Execution é vinculada (bound) a no máximo uma Session ativa por vez** através de um *session binding* registrado. Assim, a Session é do executor; o binding é do trabalho.
- **Política de isolamento de contexto:** por padrão cada Execution abre uma **Session nova** (evita contaminação de contexto entre Tasks). Reutilizar a Session do Agent para outra Execution só é permitido quando o runtime garante isolamento ou quando o retry usa explicitamente `resume` (a nova Execution registra `resumed_from_execution_id`).
- **Relação com Process:** uma Session tem no máximo **um Process principal ativo** (mais seus descendentes). Runtimes "um processo por turno" mantêm a Session como identificador lógico entre processos curtos; runtimes com daemon compartilhado podem ter vários Sessions num mesmo Process (caso explícito, registrado pelo adapter).
- **Relação com Runtime Adapter:** o adapter a abre, fala por ela e normaliza seus eventos; não decide quando abrir (isso é do lifecycle, após admissão).
- **Sobrevive a restart?** O Process não. A Session lógica só sobrevive se o runtime suportar `resume/attach` e o Recovery confirmar. Caso contrário passa a `LOST`/`CLOSED`.
- **Persistido:** `session_id`, `agent_id`, `runtime_id`, referência de retomada do runtime (`runtime_session_ref`, se houver), bindings (execution_id, intervalo), capability snapshot. **Volátil:** handles, buffers, PID, estado instantâneo.
- **V1.0:** o Agent iniciado manualmente abre uma *Session interativa* sem Execution (não há Tasks ainda). O modelo é o mesmo; apenas o binding é vazio.

#### Process

Instância do SO. Criado exclusivamente pelo Process Manager. **Volátil**: morrer não remove o Agent nem falha a Task; gera um fato (`process.exited/crashed`) que o Core traduz em transições de Session, Execution e Agent. Todo Process tem **ownership lógico rastreável**: `process → session → agent` e, enquanto houver trabalho, `→ execution → task` (via binding).

### 4.2 Conceitos de organização e controle

| Conceito | Definição |
| --- | --- |
| **Project** | Espaço de trabalho lógico associado a um diretório/repositório; fronteira de isolamento lógico de agentes, tasks, contexto, skills, políticas e permissões. Não é o repositório em si. |
| **User Objective** | Intenção declarada pelo usuário (ou por uma superfície) em linguagem natural, ainda sem estrutura. |
| **Task Graph** | DAG de Tasks e dependências. Existe em duas formas: *Proposed* (saída do Planner) e *Approved* (validada deterministicamente). |
| **Runtime** | Tipo de motor (Claude Code, Codex…) descrito pelo contrato `AgentRuntime` e implementado por um Runtime Adapter. |
| **Workspace / Worktree** | Diretório onde a Execution trabalha. Worktree é uma das estratégias de isolamento (seção 28), não a única. |
| **Isolation Policy** | Regra que escolhe o isolamento *suficiente* para uma Task: `shared`, `locks`, `worktree` ou `readonly` (seção 27.0). |
| **Context** | Informação entregue a uma Execution, em camadas e com orçamento; nunca "tudo que o Cortex sabe". |
| **Message** | Comunicação dirigida e estruturada (agente↔agente, agente↔Cortex). |
| **Event** | Fato ocorrido, publicado a interessados (pub/sub). |
| **Capability** | O que um runtime/sessão *consegue* fazer. |
| **Permission** | O que é *permitido* fazer, por escopo. |
| **Policy** | Regras determinísticas allow/deny/prefer que governam decisões. |
| **Resource / Reservation** | Recurso finito (slots de processo, concorrência, CPU/RAM, locks…) e a reserva dele **ligada a uma Execution**. |
| **Review** | Task de verificação do resultado de outra Task (veredito estruturado). |
| **Approval** | Decisão humana (ou política pré-aprovada) sobre uma ação pendente. |

### 4.3 Conceitos que parecem iguais, mas não são

| Par | Diferença | Por que importa |
| --- | --- | --- |
| **Agent ≠ Task** | Agent é *quem*; Task é *o quê*. Um Agent executa várias Tasks; uma Task pode ser executada por vários Agents (em Executions diferentes). | Concluir uma Task não encerra o Agent. |
| **Task ≠ Execution** | Task é a intenção durável; Execution é uma tentativa. | Retry, fallback, troca de agente/runtime e histórico dependem disso. |
| **Execution ≠ Process** | Execution é uma tentativa lógica; Process é um recurso do SO. Uma Execution pode usar zero (aguardando admissão), um ou, em runtimes "por turno", vários processos sucessivos. | Process morto ≠ Task falha. |
| **Agent ≠ Runtime Session** | O Agent persiste; a Session é a conexão atual com o runtime. | Agent pode estar `READY` sem Session. |
| **Agent ≠ Process** | Agent existe sem processo. | Base de "agentes cadastrados ≠ processos ativos". |
| **Session ≠ Process** | Session é lógica (contexto do runtime); Process é físico. | Alguns runtimes retomam Session em outro Process. |
| **Agent ≠ Runtime** | Agent é a entidade; Runtime é o motor. | A UI fala em Agents; só adapters falam em runtimes. |
| **Retry ≠ Resume** | Retry cria nova Execution (possivelmente em outro Agent/runtime). Resume é uma operação do runtime que a nova Execution usa para continuar uma Session anterior. | Resume só existe se modelado como capability. |
| **Event ≠ Message** | Fato publicado vs. comunicação dirigida com entrega e resposta. | Garantias diferentes (seções 18–19). |
| **Command ≠ Event** | Comando pede (pode ser recusado); evento relata. | Evita RPC disfarçado. |
| **Capability ≠ Permission** | *Consegue?* vs. *Pode?* | Ambos são necessários. |
| **Policy ≠ Permission** | Policy é o conjunto de regras; permission é a autorização resultante. | Policies decidem, permissions registram. |
| **Router ≠ Scheduler** | Router: *quem*. Scheduler: *quando*. | Rotear não inicia processo; agendar não escolhe modelo. |
| **Planner ≠ Orchestrator** | Planner propõe *o quê*; Orchestrator coordena a execução do grafo aprovado. | Planner pode usar LLM; Orchestrator é determinístico. |
| **Supervisor ≠ Orchestrator** | Supervisor verifica a saúde da Execution; Orchestrator decide as consequências para a Task. | Nenhum dos dois é agente LLM. |
| **Review ≠ Approval** | Review avalia trabalho; approval autoriza ação. | Um review pode levar a uma approval de merge. |

### 4.4 Estrutura do domínio

```text
Project
 ├── Agent* ─── owns ──► Runtime Session (≤1 ativa) ─── owns ──► Process principal (≤1 ativo) + descendentes
 │       ▲                      ▲
 │       │ executed by (1)      │ bound by (≤1 ativa)
 ├── Task* ───── has ──► Execution*  ──── uses ──► Workspace (worktree | locks | shared | readonly)
 │                           └──────── holds ──► Resource Reservation
 └── Policies · Permissions · Skills · Hooks · Behaviors (config)
```

Leitura: uma **Task** possui várias **Executions** (histórico). Cada Execution é executada por exatamente um **Agent**, que é dono de uma **Session**, que é dona de um **Process**. A Execution *usa* a Session (binding), não a possui. Esta é a estrutura mais coerente com o restante da arquitetura porque preserva o Agent como entidade estável (sobrevive a retries), a Execution como registro imutável e o Process como detalhe volátil.

### 4.5 Identidade e IDs

- Todo recurso de domínio tem **ID único, estável e persistível**: `project_id`, `agent_id`, `task_id`, `execution_id`, `session_id`, `process_id`, `message_id`, `event_id`, `correlation_id`, `worktree_id`.
- IDs não dependem de posição visual, nome exibido ou PID. `display_name` é metadado.
- **PID não é identidade.** O Cortex mapeia `process_id` interno → PID + hora de criação para validar posse.
- `execution_id` é o principal eixo de correlação operacional (recursos, logs, processo, worktree, custo, resultado).

### 4.6 Perguntas de verificação do modelo

Qualquer leitor (ou agente de código) deve responder sem ambiguidade:

| Pergunta | Resposta |
| --- | --- |
| Uma Task terminou. O Agent necessariamente terminou? | **Não.** O Agent continua existindo (normalmente `READY`). |
| Um Agent morreu. A Task necessariamente falhou? | **Não necessariamente.** A Execution falha; a Task segue *retryable* conforme a política. |
| Um Process morreu. O Agent foi removido? | **Não.** O Process é volátil; o Agent continua existindo (possivelmente `CRASHED`, recuperável). |
| Retry cria o quê? | **Uma nova Execution**, salvo quando o runtime tem `resume` explicitamente modelado (ainda assim, nova Execution com `resumed_from`). |
| Quem decide o quê? | Planner → o que fazer · Orchestrator → coordenação · Router → quem · Scheduler → quando · Supervisor → se está saudável · ProcessManager → como o processo é controlado · ResourceManager → se há recursos. |
| Um Agent pode criar outro Agent diretamente? | **Não.** Solicita spawning; o Cortex valida e cria Task/Execution/Agent conforme a política. |
| Todo Agent precisa ter processo? | **Não.** Pode existir sem processo ativo. |
| Todo Process pertence a uma Execution? | Todo Process controlado pelo Cortex tem **ownership lógico rastreável** (`session → agent`, e `execution → task` enquanto houver trabalho). Em V1.0 ou em sessões interativas ociosas não há Execution, mas há Session e Agent. |
## 5. Arquitetura geral

### 5.1 Visão em camadas de componentes

```text
┌───────────────────────────────────────────────────────────────┐
│   Superfícies:  Desktop UI    │    CLI     │   MCP Server     │
└───────────────┬───────────────┴─────┬──────┴────────┬─────────┘
                ▼                     ▼               ▼
┌───────────────────────────────────────────────────────────────┐
│                  Cortex API  (Application Layer)               │
│        comandos e consultas; validação; permissão             │
└───────────────┬───────────────────────────────────────────────┘
                │
 ┌──────────────┼──────────────────────────────────────────────┐
 │              ▼         CORTEX CORE (Domain)                 │
 │  Planner → Graph Validator → Orchestrator → Router →         │
 │  Scheduler → Execution Manager → Agent Manager               │
 │  Agent Supervisor · Task Graph · Autonomy Controller         │
 │  Policy Engine · Capability Registry · Permission System     │
 │  Context Manager · Event Bus · Message Bus                   │
 │  File Ownership · Loop Detector · Hooks/Behaviors            │
 └──────────────┬───────────────────────────────────────────────┘
                │ (portas / interfaces)
 ┌──────────────▼───────────────────────────────────────────────┐
 │                 INFRASTRUCTURE                               │
 │  Process Manager · Resource Manager · Git Manager            │
 │  Persistence (+ Journal na V2) · Recovery · Diagnostics      │
 │  Runtime Adapters (Claude Code | Codex | OpenCode | Gemini…) │
 │  Filesystem · OS (Windows) · Logging/Metrics                 │
 └──────────────────────────────────────────────────────────────┘
```

`Resource Manager` e `Process Manager` ficam na infraestrutura porque tocam o SO; suas **políticas** (limites, prioridades) são parametrizadas pelo Domain. Nem todos os componentes existem em todas as versões (seções 54–56): a V1.0 usa apenas Cortex API, Agent Manager, Process Manager, um Runtime Adapter, Persistence básica e UI.

### 5.2 Explicação de cada componente

| Componente | Em uma frase | Seção |
| --- | --- | --- |
| **UI / CLI / MCP** | Superfícies sobre os mesmos casos de uso do Core. | 36–40 |
| **Cortex API** | Fachada de comandos e consultas; ponto único de entrada. | 6.2 |
| **Planner** | Converte um User Objective em um *Proposed Task Graph* (pode usar LLM). | 16.6 |
| **Graph Validator** | Valida deterministicamente o grafo proposto; só grafos validados viram *Approved*. | 16.6 |
| **Orchestrator** | Coordena o trabalho do grafo aprovado: avança Tasks, consome resultados, aplica política de retry à Task. | 5.6 |
| **Router** | Escolhe *quem* (runtime/modelo/agente) pode executar uma Task. | 22 |
| **Scheduler** | Decide *quando* uma Execution pode começar (elegibilidade, recursos, política). | 14 |
| **Execution Manager** | Cria e mantém Executions e seu ciclo de vida; liga Task, Agent, Session, reserva e workspace. | 15 |
| **Agent Manager** | Dono do ciclo de vida do Agent e das Sessions; fala com o Runtime Adapter. | 8 |
| **Agent Supervisor** | Verifica se cada Execution está saudável; aplica timeout, stall, cancelamento. | 17 |
| **Task Graph** | Mantém DAG, dependências e propagação de estado entre Tasks. | 16 |
| **Process Manager** | Cria, acompanha e encerra processos do SO. | 12 |
| **Resource Manager** | Admission control e reservas por Execution. | 13 |
| **Event Bus / Message Bus** | Fatos pub/sub / mensagens dirigidas. | 18–19 |
| **Context Manager** | Monta o contexto mínimo por Execution. | 21 |
| **Capability Registry / Policy Engine** | O que é possível / o que é desejado e permitido. | 23, 22 |
| **Permission System / Autonomy Controller** | Autorização, aprovações, modos e quotas. | 24–25 |
| **File Ownership / Git Manager** | Isolamento lógico e físico do workspace. | 27–28 |
| **Persistence / Recovery** | Estado durável, histórico e reconciliação. | 30–31 |
| **Runtime Adapters** | Traduzem `AgentRuntime` para cada CLI. | 10–11 |

### 5.3 Quem chama quem

Fluxo canônico de **comando** para "realizar um objetivo" (V2):

```text
User Objective
   → Cortex API (valida, permissão básica)
   → Planner (propõe)  → Graph Validator (valida)  → Task Graph aprovado
   → Orchestrator (marca Tasks READY quando dependências cumpridas)
   → Router (decisão: runtime/modelo/agente elegíveis)
   → Scheduler (elegibilidade → política → Resource Manager: admissão)
   → Execution Manager (cria Execution ADMITTED, workspace/isolamento, contexto)
   → Agent Manager (ativa o Agent; abre/vincula Runtime Session via Adapter)
   → Process Manager (cria o Process) → OS
```

Fluxo canônico de **fatos** (eventos) de volta:

```text
OS / Process → Process Manager → Runtime Adapter (normaliza) → Event Bus
   → { Execution Manager, Agent Manager, Supervisor, Observability, UI, Hooks, Persistence }
```

Cadeia de consequências de uma falha: `process.crashed` → Session `LOST` → Execution `CRASHED` → Supervisor classifica → Orchestrator decide o destino da **Task** (retry/fallback/falha) → Scheduler agenda a nova Execution. O Agent é tratado em paralelo (restart limitado ou `CRASHED`).
### 5.4 Quem NÃO deve chamar quem

Essas proibições são tão importantes quanto as permissões.

| Origem | Não pode chamar diretamente | Deve usar |
| --- | --- | --- |
| UI | Process Manager, Runtime Adapters, filesystem de worktrees, Git | Cortex API |
| UI | Persistência diretamente | Cortex API / queries |
| CLI | Regras de negócio próprias | Cortex API / mesmos serviços |
| MCP Server | Process Manager, Permission bypass | Cortex API (que aplica permission) |
| Scheduler | Criar subprocessos | Agent lifecycle → Adapter → Process Manager |
| Router | Iniciar processos, alterar recursos | Retorna uma **decisão**; Scheduler executa |
| Runtime Adapter | Scheduler, Policy global, Resource Manager (decisão), outros adapters | Emite eventos; recebe comandos do Core |
| Process Manager | Conhecer tarefas, políticas, agentes além do owner/session | Apenas owner ID e resource ID |
| Agente (LLM) | Process Manager, Resource Manager, filesystem do Cortex | Cortex MCP / Message Bus (pedidos) |
| Hooks/Behaviors | Elevar privilégio, ignorar Permission System | Executam dentro do mesmo enforcement |
| Context Manager | Decidir roteamento ou permissões | Fornece contexto; não decide |
| Supervisor | Executar o trabalho da tarefa | Apenas observa, cancela, reinicia via comandos do Core |
| Event Bus | Conter lógica de negócio | Apenas transporta fatos |

### 5.5 Direção das dependências

`Presentation → Application → Domain/Core → (portas) ← Infrastructure`: o Domain define as portas, a Infrastructure as implementa, e nada no Domain importa a Infrastructure concreta (detalhes e proibições em 6.5).

### 5.6 Fronteiras de responsabilidade (regra central)

```text
Planner          = O QUE precisa ser feito
Orchestrator     = COORDENA o trabalho
Router           = QUEM deve executar
Scheduler        = QUANDO pode executar
Supervisor       = A EXECUÇÃO ESTÁ CORRETA/SAUDÁVEL?
ProcessManager   = COMO o processo é criado e controlado
ResourceManager  = HÁ RECURSOS para executar?
```

| Componente | Decide | Produz | **Não** faz |
| --- | --- | --- | --- |
| **Planner** | Decomposição do objetivo | *Proposed Task Graph* | Validar a si mesmo, rotear, agendar, executar |
| **Graph Validator** | Se o grafo é estruturalmente válido e permitido | *Approved Task Graph* ou lista de violações | Planejar, corrigir sozinho com LLM |
| **Orchestrator** | Qual Task fica `READY`, o que fazer quando uma Task conclui/falha (inclusive política de retry da Task), quando pedir review | Transições de Task; pedidos de roteamento | Escolher agente, reservar recurso, criar processo, vigiar saúde |
| **Router** | Quais candidatos são elegíveis e qual é o escolhido (+ fallbacks) | `RoutingDecision` | Iniciar nada, reservar recursos |
| **Scheduler** | Se e quando uma Execution pode começar | Execution `QUEUED→ADMITTED` | Escolher modelo, criar subprocessos |
| **Execution Manager** | Estado da Execution e vínculos | Registro da Execution | Decidir retry da Task |
| **Agent Manager** | Ativação/parada do Agent e abertura de Sessions | Transições de Agent/Session | Decidir qual Task o Agent executa |
| **Supervisor** | Se a Execution está saudável; quando interromper/cancelar | Fatos classificados (`execution.stalled`, incidentes) e comandos de cancel/kill via Core | Decidir o destino da Task, escolher outro agente |
| **Process Manager** | Como criar, medir e encerrar a árvore | Fatos `process.*` | Conhecer Tasks/policies |
| **Resource Manager** | Admitir, enfileirar ou negar | Reservas ligadas a Executions | Escolher quem executa |

**Exemplo.** O usuário pede: *"Crie autenticação na API."*

1. **Planner** propõe `Design → {Implementation} → Tests → Security Review`.
2. **Graph Validator** confirma: sem ciclos, capabilities satisfazíveis, limites ok.
3. **Orchestrator** marca `Design` como `READY`; ao concluir, libera `Implementation`.
4. **Router** devolve: runtime X (modelo M) elegível; fallback Y.
5. **Scheduler** só cria a Execution quando há vaga: `QUEUED → ADMITTED` (Resource Manager reservou).
6. **Execution Manager** abre a Execution; **Agent Manager** ativa um Agent e uma Session; **Process Manager** cria o Process.
7. **Supervisor** observa a Execution; se ficar parada, interrompe e emite o fato.
8. **Orchestrator** decide: retry (nova Execution, talvez via fallback do Router) ou Task `FAILED`.

Nenhum componente absorve a responsabilidade de outro. Sinais de violação: Router chamando Process Manager; Scheduler escolhendo modelo; Supervisor reiniciando Task; Orchestrator criando subprocesso; Planner aprovando o próprio grafo.

### 5.7 Do objetivo à execução (pipeline)

```text
User Objective
      ↓
Planner               (pode usar LLM; saída é uma proposta)
      ↓
Proposed Task Graph
      ↓
Graph Validator       (determinístico: autoridade final sobre validade)
      ↓
Approved Task Graph   (+ aprovação do usuário conforme modo de autonomia)
      ↓
Orchestrator → Router → Scheduler → Execution → Agent → Runtime Session → Process
```

Na V1.5 o "Planner" é mínimo (o usuário cria Tasks, ou uma decomposição simples) e a validação é a básica do Task model. O pipeline completo é V2.

---

## 6. Camadas arquiteturais

### 6.1 Presentation Layer

**Responsável por:**

- desktop UI (janela, navegação, telas, terminal embutido, logs, timeline, dashboard);
- renderização do estado apresentado ao usuário;
- captura de comandos do usuário e sua tradução para chamadas da Cortex API;
- loading, sucesso, falha e estados inativos coerentes com o Core.

**Também faz parte da camada de apresentação (apenas como superfície):** CLI e MCP Server — porque são *front doors* do mesmo Core. Eles são adaptadores de entrada; não contêm regra de negócio.

**Não pode:**

- gerenciar processos;
- conhecer detalhes de CLIs específicas;
- inventar estados que o Core não conhece;
- acessar persistência diretamente;
- executar decisões de permissão (a UI *pode* ocultar ações; o **enforcement** está no Core).

### 6.2 Application Layer

**Responsável por:**

- **Cortex API**: comandos (escrita) e consultas (leitura) separados quando isso reduz acoplamento;
- casos de uso: `CreateAgent`, `StartAgent`, `StopAgent`, `CreateObjective`, `RunTask`, `RequestSpawn`, `ApproveAction`...;
- validações centralizadas, iguais para UI, CLI e MCP;
- orquestração de workflows que cruzam vários componentes do Domain;
- mapeamento de erros de domínio para erros estruturados consumíveis pelas superfícies.

**Garantia:** UI, CLI e MCP produzem o **mesmo efeito** para o mesmo comando, porque passam pelo mesmo caso de uso.

### 6.3 Domain/Core Layer

**Responsável por:**

- entidades: Project, Agent, Task, Execution, Message, Event, Policy, Permission, Capability;
- state machines de Agent, Task, Execution e Process (e o registro de estados da Session);
- serviços de domínio: Orchestrator, Scheduler, Router, Task Graph, Supervisor, Autonomy Controller, Policy Engine, Context Manager;
- regras e invariantes (seção 60);
- definição das **portas** exigidas da infraestrutura.

**Características:**

- Código predominantemente **puro e determinístico**.
- Testável sem processos reais, sem disco real, sem relógio real (com portas injetáveis).
- Não conhece CLIs, Windows, Git CLI, banco específico.

### 6.4 Infrastructure Layer

**Responsável por:**

- **Process Manager** e interação com o SO (spawn, árvores, sinais/terminação, métricas);
- **Resource Manager** (coleta de métricas e enforcement dos limites decididos pelo Domain);
- **Runtime Adapters** (tradução para cada CLI);
- **Git Manager** (comandos Git, worktrees);
- **Persistence / Journal / Recovery** (implementação das portas de armazenamento);
- filesystem, logging, métricas, relógio, descoberta de diretórios do Cortex;
- Diagnostics (verificação de ambiente).

**Característica:** é a camada mais sensível a plataforma. Windows é tratado aqui como ambiente real (seção 47).

### 6.5 Regras de dependência

**Permitido:**

| De | Para |
| --- | --- |
| Presentation | Application |
| Application | Domain (e portas) |
| Domain | Portas que ele próprio define |
| Infrastructure | Domain (para implementar portas e usar tipos de domínio) |
| Composition root (entrypoint) | Todas, para montar o grafo de dependências |

**Proibido:**

| De | Para | Motivo |
| --- | --- | --- |
| Domain | Infrastructure concreta | Quebra testabilidade e troca de implementação |
| Domain | Presentation | Domínio não conhece UI |
| Application | Infrastructure concreta | Deve depender de portas |
| Presentation | Domain/Infrastructure direto | Criaria segundo caminho de negócio |
| Adapter A | Adapter B | Acoplamento entre runtimes |
| Qualquer camada | Biblioteca de CLI específica (fora do adapter) | Vaza detalhe de runtime |

### 6.6 Composition root e lifecycle da aplicação

Deve existir **um único entrypoint** que monta o grafo de dependências e conduz o ciclo:

```text
startup ──► (carrega e valida configuração)
        ──► (inicializa logging, persistência, journal)
        ──► (executa Recovery: reconcilia estado persistido com realidade do SO)
        ──► (inicializa serviços do Core e adapters)
        ──► ready
        ──► ... operação ...
        ──► shutdown (para aceitar novos comandos; encerra agentes com graça; libera recursos; persiste estado final)
```

Regras:

- Configuração é **explícita e validada na inicialização**; falha de configuração é erro de startup com mensagem acionável.
- O Recovery acontece **antes** de aceitar comandos de execução.
- O shutdown **nunca** deixa processos filhos órfãos; se o shutdown gracioso falhar, há escalonamento para término forçado da árvore de processos.
- Dois caminhos de inicialização paralelos (um para UI, outro para CLI) são proibidos: ambos usam o mesmo composition root (ou a mesma biblioteca de bootstrap).

---

## 7. Cortex Core

### 7.1 Definição e responsabilidade

O **Cortex Core** é o conjunto de serviços de domínio e aplicação que implementam as regras do sistema, independente de como o usuário o acessa (UI, CLI, MCP) e de qual runtime executa o trabalho.

O Core é a **única fonte de verdade** sobre: quais agentes existem, em que estado estão, quais tarefas existem, quem pode fazer o quê, quantos recursos estão em uso e o que aconteceu.

Responsabilidades do Core:

1. manter o modelo de domínio (agentes, tarefas, execuções, mensagens, eventos, políticas);
2. aplicar state machines e invariantes;
3. coordenar a execução por meio de Orchestrator, Scheduler, Router e Supervisor;
4. impor permissões, quotas e modos de autonomia;
5. emitir eventos sobre cada mudança relevante;
6. definir portas para infraestrutura e consumir resultados normalizados dela;
7. expor comandos e consultas estáveis para as superfícies.

### 7.2 Ciclo de vida do Core

| Fase | O que acontece | Garantia ao final |
| --- | --- | --- |
| **Boot** | Configuração carregada e validada; logger e persistência inicializados | Configuração coerente ou erro acionável |
| **Reconcile** | Recovery lê o estado persistido e confronta com a realidade (processos vivos, worktrees existentes) | Nenhum agente em estado "ativo" sem processo correspondente; órfãos tratados |
| **Wire** | Serviços e adapters montados; subscribers registrados | Grafo de dependências consistente |
| **Ready** | Aceita comandos e consultas | Evento `core.ready` emitido |
| **Operate** | Execução normal | Invariantes mantidas |
| **Drain** | Shutdown iniciado: para de aceitar novas tarefas; sinaliza agentes | Nenhum novo processo criado |
| **Stop** | Agentes encerrados (graça → força), recursos liberados, estado persistido | Nenhum processo filho órfão |

### 7.3 APIs internas (conceituais)

O Core expõe dois conjuntos separados.

**Comandos (escrita) — podem ser recusados, retornam resultado estruturado:**

```text
CreateProject(spec)              → project_id
CreateAgent(spec)                → agent_id
StartAgent(agent_id, opts)       → start_result      (idempotente se já ativo)
StopAgent(agent_id, mode)        → stop_result       (idempotente se inativo)
RestartAgent(agent_id)           → restart_result    (preserva identidade e config)
SendToAgent(agent_id, input)     → delivery_result
CreateObjective(project_id, text)→ objective_id / task_ids
RunTask(task_id)                 → execution_id / schedule_result   (cria Execution; não inicia Process)
CancelTask(task_id, scope)       → cancel_result
RequestSpawn(parent_id, spec)    → spawn_decision
ApproveAction(request_id, d)     → approval_result
SetAutonomyMode(scope, mode)     → ok
```

**Consultas (leitura) — sem efeito colateral, retornam snapshots imutáveis:**

```text
ListProjects / ListAgents / ListTasks / GetTaskGraph
GetAgentState(agent_id)          → snapshot
GetResourceSnapshot()            → métricas + limites + fila
GetTimeline(filter)              → eventos correlacionados
GetDiagnostics()                 → resultado do doctor
```

**Regras de API:**

- Nunca expor objetos internos mutáveis; sempre **snapshots** ou DTOs.
- Erros são estruturados: `{ code, category, message, cause?, remediation?, correlation_id }`, com categorias `user | integration | internal` (mais as de failure model, seção 45).
- Toda operação carrega (ou gera) um `correlation_id`.
- Comandos são validados no Application Layer antes de chegar ao Domain.

### 7.4 Dependências do Core

O Core depende de **portas**, não de implementações. Portas esperadas:

| Porta | Fornece |
| --- | --- |
| `ProcessPort` | criar, observar, interromper, encerrar processos |
| `RuntimePort` (`AgentRuntime`) | contrato do runtime |
| `StoragePort` | persistência de entidades, snapshots, journal |
| `GitPort` | status, branch, worktree, commit, merge |
| `ClockPort` | tempo (para timeouts e testes determinísticos) |
| `ResourceProbePort` | métricas de CPU/RAM/processos quando disponíveis |
| `LogPort` | logging estruturado |
| `FilesystemPort` | caminhos, existência, atomic write |
| `IdPort` | geração de IDs |

`ClockPort` e `IdPort` existem para tornar o Core **determinístico em teste**: tempo e IDs são injetados.

### 7.5 Estado do Core

Dois tipos de estado, explicitamente separados:

1. **Estado durável (config + domínio):** projetos, agentes (config), tarefas, grafo, permissões, políticas, mensagens e eventos relevantes. Precisa de persistência.
2. **Estado volátil de execução:** PIDs, handles, buffers de saída, timers, contagem instantânea de recursos. Reconstruível/descartável; só o suficiente para recovery é persistido.

Regra: **não misturar** os dois no mesmo objeto. Um agente tem uma *definição* (durável) e uma *instância de execução* (volátil).

### 7.6 Eventos do Core

O Core emite eventos para cada transição de estado e decisão relevante (seção 18). Ele também **consome** eventos para reagir (por exemplo, `agent.crashed` → Supervisor decide retry; `resource.limit_reached` → Scheduler adia).

### 7.7 Erros e recovery no Core

- Falhas de infraestrutura chegam como **erros estruturados** através das portas.
- O Core nunca deixa uma exceção de adapter derrubar o processo principal.
- O Core mantém "estado conhecido": se uma operação falha no meio, o estado é registrado como o que realmente é (por exemplo, `FAILED` com causa), nunca "meio-iniciado" indefinido.
- Recovery é responsabilidade de componente dedicado (seção 31), invocado no Boot e disponível sob demanda.

### 7.8 Por que o Core não pode depender de uma CLI específica

1. **Evolução:** CLIs mudam flags, formatos e comportamento de versão para versão. Se o Core tiver `if (cli == "claude")`, cada mudança vira regressão no coração do sistema.
2. **Extensibilidade:** adicionar um novo runtime exigiria alterar o Core. O objetivo é o oposto: *adicionar um adapter e nada mais*.
3. **Testabilidade:** o Core precisa ser testado com runtimes falsos/determinísticos sem instalar nada.
4. **Honestidade:** capabilities diferentes devem ser expressas como capabilities, não escondidas em condicionais.
5. **Segurança:** o parsing de saída de CLI é superfície de ataque (a saída pode conter conteúdo malicioso). Confinar isso ao adapter limita o dano.

---

## 8. Agent Model

### 8.1 Definição

Um **Agent** é um executor lógico persistente: identidade, configuração, runtime, capabilities efetivas e permissões. Compõe-se de uma **definição durável** e, quando ativo, de uma **instância de execução volátil**. O Agent **não é** uma Task, uma Execution, uma Session nem um Process (seção 4).

### 8.2 Campos conceituais

**Definição (durável):**

| Campo | Descrição |
| --- | --- |
| `agent_id` | ID único, estável (≠ `display_name`, ≠ PID) |
| `display_name` | Nome legível |
| `project_id` | Projeto |
| `runtime_id` / `model` | Runtime (via adapter) e modelo preferido, se suportado |
| `runtime_config` | Configuração necessária para iniciar (sem segredos em claro) |
| `capabilities` | Efetivas: interseção entre o confirmado pelo runtime e restrições do projeto |
| `permissions` | Permissões efetivas / referência a políticas |
| `lifecycle_policy` | `persistent` (padrão) ou `ephemeral` (seção 8.4) |
| `origin` | `user` ou `spawned` (+ `parent_agent_id`, `spawn_task_id`, `spawn_depth`) |
| `metadata`, `created_at`, `updated_at` | Rótulos livres (sem acoplar a CLI), timestamps |

**Instância (volátil):** `state`; `session_id` (0..1 ativa); `current_execution_id` (0..1); `last_activity`; contadores de crash para detectar crash loop. O Process é alcançado **via Session**, não guardado como campo do Agent.

### 8.3 Regras

1. **Criado ≠ iniciado.** `CREATED` não tem Session nem Process.
2. **Display name ≠ ID.** Renomear não altera identidade.
3. **Um Agent hospeda no máximo uma Execution ativa por vez**, salvo capability `parallel_execution` confirmada **e** autorizada por política.
4. **Um Agent tem no máximo uma Session ativa** e, por consequência, no máximo um Process principal ativo (invariantes I-A1, I-A3).
5. **Task concluída não altera o Agent:** ele volta a `READY` (ou a `STOPPING` se `ephemeral`).
6. **Capabilities efetivas** nunca excedem o confirmado pelo runtime.
7. **Metadados sem acoplamento a CLI.** Um campo `claude_flag_x` no Agent é sintoma de vazamento.
8. **Configuração de início** suficiente para recriar a Session após crash.
9. **Segredos** nunca em `metadata` nem em logs.
10. **Remoção** impede novas operações no ID, exige Session/Process encerrados e libera ownership/worktree associados (8.5).

### 8.4 Política de lifecycle: persistent × ephemeral

Não existe um "Agent de escopo único" como estado ou confusão com Task. Existe uma **política**:

| Política | Comportamento ao fim da Execution | Uso típico |
| --- | --- | --- |
| `persistent` (padrão) | Agent volta a `READY`; pode receber outra Task; pode ter o Process liberado por ociosidade (permanecendo `READY` ou `STOPPED`) | Agents criados pelo usuário |
| `ephemeral` | Quando não há mais Tasks vinculadas, o Agent segue `STOPPING → STOPPED → removido` (cleanup automático) | Agents criados por spawning para uma Task específica |

Um Agent `ephemeral` ainda é um Agent: tem ID, definição e histórico; apenas sua **existência** é limitada por política. A conclusão de **sua Task** é o gatilho de cleanup, não o estado do Agent.

### 8.5 Remoção, arquivamento e cleanup

- Remover apaga (ou marca como removida, conforme retenção) a definição e libera ownership, reservas e associações.
- Worktrees com trabalho não integrado não são apagadas silenciosamente; o usuário decide.
- Executions e eventos históricos que referenciam o Agent são preservados conforme a política de retenção (o histórico não depende de o Agent existir).

---

## 9. State Machines e Lifecycles

O Cortex tem **quatro máquinas de estado conceituais**, com responsabilidades distintas. Cada estado pertence a **exatamente uma** máquina; um mesmo nome (`FAILED`, `WAITING`, `COMPLETED`, `CANCELLED`) pode existir em mais de uma, mas com significado e dono próprios.

| Máquina | Representa | Dono (único autorizado a mutar) | Persistência | Pergunta |
| --- | --- | --- | --- | --- |
| **Agent Lifecycle** | Disponibilidade do executor | Agent Manager | Durável (estado lógico) | O executor está disponível? |
| **Task Lifecycle** | Progresso do trabalho | Orchestrator | Durável | O trabalho foi feito? |
| **Execution Lifecycle** | Uma tentativa | Execution Manager | Durável; imutável após terminal | O que aconteceu nesta tentativa? |
| **Process Lifecycle** | O processo do SO | Process Manager | Volátil (só metadados de reconciliação) | O processo vive? |

A **Runtime Session** tem um registro de estados pequeno (9.6), dono Agent Manager.

### 9.1 Princípios

1. Toda mudança de estado passa pela máquina do seu dono; ninguém atribui `state = X`.
2. Transição inválida é **erro de domínio** (`InvalidStateTransition {machine, from, to}`): o estado não muda, o erro é registrado (`state.invalid_transition`) e a superfície mostra mensagem operacional.
3. Toda transição válida emite evento com `from`, `to`, `reason`, `correlation_id`.
4. Fatos observados (processo morreu, timeout, resposta do runtime) **causam** transições; **não são** o estado.
5. As máquinas se sincronizam por **eventos e comandos**, nunca por escrita cruzada (9.7).
6. Estados terminais são estáveis; "reiniciar" cria **novo ciclo** (nova Execution; novo start do Agent), nunca reabre o registro terminal.

### 9.2 Agent Lifecycle

**Responsabilidade:** disponibilidade do executor. Não descreve o progresso de nenhuma Task.

| Estado | Significado | Entra por | Sai para | Proibido |
| --- | --- | --- | --- | --- |
| `CREATED` | Definido e válido; nunca iniciado; sem Session/Process | `CreateAgent` | `STARTING`, remoção | Receber Execution; enviar entrada |
| `STARTING` | Admissão concedida; abrindo Session/Process | `start` (com reserva) | `READY`, `FAILED`, `CRASHED`, `STOPPING` | Receber Execution; segundo `start` (idempotente) |
| `READY` | Session viva, **sem Execution ativa**; disponível | Fim do start; fim de Execution; fim de `BLOCKED` | `BUSY`, `STOPPING`, `CRASHED`, `FAILED`, `BLOCKED` | Reportar progresso de trabalho inexistente |
| `BUSY` | Hospeda uma Execution ativa (qualquer estado não-terminal dela, inclusive `WAITING`) | Execution vinculada | `READY` (Execution terminou), `STOPPING`, `CRASHED`, `FAILED`, `BLOCKED` | Receber segunda Execution (salvo `parallel_execution`) |
| `STOPPING` | Encerramento gracioso em curso | `stop`; política ephemeral/ociosidade; shutdown | `STOPPED`, `CRASHED` | Receber Execution |
| `STOPPED` | Sem Session nem Process, por decisão (reiniciável) | Fim do stop | `STARTING`, remoção | Receber Execution |
| `FAILED` | Falha lógica do **executor** (erro de start, auth inválida, health ruim persistente) | Erro classificado como falha | `STARTING` (restart explícito/limitado), remoção | Receber Execution |
| `CRASHED` | Process/Session morreu **sem pedido** | `process.crashed`, Recovery | `STARTING` (restart limitado), `BLOCKED`, remoção | Ser tratado como `FAILED` |
| `BLOCKED` | Executor indisponível por condição externa (crash loop, capability perdida, credencial, runtime ausente) | Supervisor/Policy/Diagnostics | `READY`/`STARTING` ao resolver; remoção | Consumir Process desnecessário |

- **Eventos:** `agent.created/starting/ready/busy/stopping/stopped/failed/crashed/blocked/removed` + `agent.state_changed`.
- **Persistência:** definição sempre; estado lógico persistido para reconciliação.
- **Recovery:** no boot, todo Agent persistido como `STARTING/READY/BUSY/STOPPING` é reconciliado com a realidade (9.8): sem Session/Process confirmados → `CRASHED`.
- **Notas:** `WAITING` e `REVIEWING` **não** são estados do Agent: um Agent aguardando aprovação está `BUSY` (e a Execution está `WAITING`). `COMPLETED` **não** existe no Agent: o término de trabalho é da Task/Execution. `IDLE` foi substituído por `READY`.

### 9.3 Task Lifecycle

**Responsabilidade:** progresso do trabalho, independentemente de quem o execute.

| Estado | Significado | Entra por | Sai para |
| --- | --- | --- | --- |
| `CREATED` | Existe no grafo; dependências não satisfeitas ou grafo ainda não aprovado | Criação/aprovação | `READY`, `CANCELLED`, `BLOCKED` |
| `READY` | Dependências ok; elegível para routing/scheduling (inclui "aguardando retry/backoff") | Dependências concluídas; falha retryable | `RUNNING`, `BLOCKED`, `CANCELLED` |
| `RUNNING` | Há ao menos uma Execution ativa | Execution criada/admitida | `WAITING`, `REVIEWING`, `COMPLETED`, `READY` (retry), `FAILED`, `BLOCKED`, `CANCELLED` |
| `WAITING` | A Execution ativa aguarda algo externo (usuário, aprovação, outro agente, lock) | Execution `WAITING` | `RUNNING`, `BLOCKED`, `CANCELLED`, `FAILED` |
| `REVIEWING` | Resultado entregue; aguarda Task de review/aprovação | Execution `COMPLETED` + política exige review | `COMPLETED`, `RUNNING` (mudanças solicitadas), `CANCELLED` |
| `COMPLETED` | Concluída com resultado registrado (e review aprovado, se exigido). **Terminal** | Resultado validado | — |
| `FAILED` | Falhou definitivamente (fatal ou retries esgotados). **Terminal** | Política de retry esgotada/fatal | — (nova Task/Execution manual cria novo ciclo) |
| `BLOCKED` | Não pode progredir: dependência `FAILED`, nenhum runtime elegível, permissão negada, loop, aprovação expirada | Orchestrator/Router/Policy | `READY`, `FAILED`, `CANCELLED` |
| `CANCELLED` | Cancelada por usuário/sistema. **Terminal** | `CancelTask` | — |

- **Eventos:** `task.created/ready/started/waiting/review_requested/completed/failed/blocked/cancelled/retry_scheduled`.
- **Persistência:** durável; `COMPLETED` exige `result`.
- **Retry:** uma falha de Execution **não** leva a Task a `FAILED`: ela volta a `READY` (com `attempts` incrementado) enquanto a política permitir.
- **Recovery:** Task `RUNNING/WAITING` sem Execution viva → reconciliada (9.8).

### 9.4 Execution Lifecycle

**Responsabilidade:** uma tentativa concreta. O estado terminal e a causa são imutáveis.

| Estado | Significado | Entra por | Sai para |
| --- | --- | --- | --- |
| `CREATED` | Criada pelo Scheduler a partir de (Task, RoutingDecision) | Scheduler | `QUEUED`, `CANCELLED` |
| `QUEUED` | Aguardando admissão (vaga, política, aprovação) | Pedido de reserva | `ADMITTED`, `CANCELLED`, `FAILED` (negada/expirada) |
| `ADMITTED` | Reserva concedida; workspace e contexto preparados | Resource Manager | `STARTING`, `CANCELLED` |
| `STARTING` | Agent sendo ativado; Session sendo aberta/vinculada | Execution Manager | `RUNNING`, `FAILED`, `CRASHED`, `CANCELLED` |
| `RUNNING` | Trabalho em curso | Session vinculada pronta | `WAITING`, `COMPLETED`, `FAILED`, `CRASHED`, `CANCELLED` |
| `WAITING` | Suspensa aguardando condição externa (`waiting_on`: user_input, approval, agent_reply, lock, resource) | Pedido de input/aprovação/lock | `RUNNING`, `FAILED` (timeout), `CRASHED`, `CANCELLED` |
| `COMPLETED` | Tentativa terminou com sucesso. **Terminal** | Adapter + validação do resultado | — |
| `FAILED` | Terminou com falha **lógica/controlada** (erro da tarefa, timeout aplicado, violação de limite). **Terminal** | Resultado negativo/Supervisor | — |
| `CRASHED` | Terminou por morte **inesperada** de Process/Session (inclui restart do Cortex). **Terminal** | `process.crashed`, Recovery | — |
| `CANCELLED` | Interrompida por decisão. **Terminal** | Comando de cancel | — |

- **Campos de resultado:** `outcome`, `cause` (`timeout`, `stalled`, `error`, `permission_denied`, `cortex_restart`, `killed_by_supervisor`…), `failure_class` (seção 45), duração, uso de recursos, referências a logs, worktree, `resumed_from_execution_id?`.
- **Eventos:** `execution.created/queued/admitted/started/waiting/resumed/completed/failed/crashed/cancelled`.
- **Persistência:** durável desde `CREATED`; imutável após terminal. É a base de histórico, retry, auditoria e custo.
- **Recovery:** Execution não terminal sem Session/Process confirmados → `CRASHED(cortex_restart | process_lost)`.
- **`COMPLETED` da Execution ≠ `COMPLETED` da Task:** com política de review, a Execution conclui, a Task vai para `REVIEWING`.

### 9.5 Process Lifecycle

**Responsabilidade:** o processo do SO. Estados descrevem fatos do SO, não intenção de negócio.

| Estado | Significado | Sai para |
| --- | --- | --- |
| `CREATED` | Registrado com owner e reserva; ainda não lançado | `STARTING`, `KILLED` |
| `STARTING` | Lançamento em curso | `RUNNING`, `CRASHED` |
| `RUNNING` | Vivo e observado | `STOPPING`, `EXITED`, `CRASHED`, `KILLED`, `LOST` |
| `STOPPING` | Encerramento solicitado (graça em curso) | `EXITED`, `KILLED`, `CRASHED` |
| `EXITED` | Terminou **por pedido** ou saída normal (guarda exit info). Terminal | — |
| `CRASHED` | Terminou **sem pedido** (exit anormal, kill externo, OOM). Terminal | — |
| `KILLED` | Encerrado à força pelo Cortex (escalonamento após graça). Terminal | — |
| `LOST` | Registro existe, mas posse/vida não pode ser confirmada (após restart). Resolvido pelo Recovery para `EXITED/KILLED/CRASHED` | — |

- **Owner lógico:** `session_id` (e daí `agent_id`); `execution_id` via binding quando há trabalho.
- **Eventos:** `process.started/exited/crashed/killed/lost/orphan_detected`.
- **Inválidas:** `EXITED → RUNNING`; reutilizar `process_id` (novo lançamento = novo `process_id`).

### 9.6 Runtime Session — registro de estados

`OPENING → ACTIVE → CLOSING → CLOSED`, com `LOST` quando o Process/transporte some sem fechamento. Eventos `session.opened/closed/lost`. A Session `ACTIVE` pode estar sem Execution vinculada (Agent `READY`) ou com uma (Agent `BUSY`).

### 9.7 Como as máquinas se relacionam

| Fato / decisão | Process | Session | Execution | Agent | Task |
| --- | --- | --- | --- | --- | --- |
| Start de Execution (admitida) | `CREATED→RUNNING` | `OPENING→ACTIVE` | `ADMITTED→STARTING→RUNNING` | `READY→BUSY` | `READY→RUNNING` |
| Execution termina com sucesso | segue (ou `EXITED` se efêmero) | binding encerrado (ou Session fechada) | `COMPLETED` | `BUSY→READY` (ou `STOPPING` se ephemeral) | `COMPLETED` ou `REVIEWING` |
| Process morre sem pedido | `CRASHED` | `LOST` | `CRASHED` | `CRASHED` | `READY` (retry) / `FAILED` / `BLOCKED` |
| Timeout aplicado pelo Supervisor | `KILLED` ou `EXITED` | `CLOSED` | `FAILED(timeout)` | `READY`/`CRASHED` | `READY` (retry) ou `FAILED` |
| Aprovação pendente | `RUNNING` | `ACTIVE` | `WAITING` | `BUSY` | `WAITING` |
| `stop` solicitado com Execution ativa | `STOPPING→EXITED` | `CLOSING→CLOSED` | `CANCELLED` | `STOPPING→STOPPED` | `READY` (se não cancelada) |
| Usuário cancela a Task | `STOPPING→EXITED` | `CLOSED` | `CANCELLED` | `READY` | `CANCELLED` |
| Restart do Cortex (processo perdido) | `LOST→…` | `LOST` | `CRASHED(cortex_restart)` | `CRASHED` | `READY` (retry seguro) ou `BLOCKED` |

Cada coluna é mutada **apenas por seu dono**, reagindo a eventos/comandos. Uma Task jamais depende do estado do Process; um Process jamais conhece a Task.

### 9.8 Transições inválidas e reconciliação

Exemplos rejeitados: `Agent CREATED→BUSY` (sem start); `Task COMPLETED→RUNNING`; `Execution COMPLETED→RUNNING` (nova tentativa = nova Execution); `Process EXITED→RUNNING`; `Agent BUSY` sem `current_execution_id`. Inconsistências *entre* máquinas (por exemplo Task `RUNNING` e nenhuma Execution viva) não são transições inválidas: são **divergências** tratadas pela reconciliação (seção 31.3) e pela verificação leve do Supervisor.

---

## 10. Runtime Abstraction

### 10.1 O que é `AgentRuntime`

`AgentRuntime` é o **contrato** que descreve como o Core interage com qualquer motor de coding agent. É a **porta** (no sentido de arquitetura hexagonal) entre o domínio e o mundo das CLIs.

### 10.2 Por que existe

- Para que **adicionar um runtime não exija modificar o Core**.
- Para que a UI, o Scheduler, o Router e o Supervisor falem a mesma língua para todos os runtimes.
- Para tornar diferenças **explícitas** (capabilities, operações não suportadas) em vez de escondê-las em condicionais.
- Para permitir testes com um runtime falso determinístico.

### 10.3 Operações conceituais

```text
interface AgentRuntime {
  // identidade e descoberta
  identity()          → { runtime_id, display_name, adapter_version, cli_version? }
  capabilities()      → CapabilitySet       (declaradas; confirmadas em runtime, ver Capability Registry)
  models()            → [ModelInfo]         (pode ser vazio/desconhecido)
  health()            → HealthStatus        (disponível? versão? autenticado? sinal de degradação?)

  // lifecycle
  start(spec)         → RuntimeSession      (cria sessão e, se necessário, processo)
  attach(session_ref) → RuntimeSession      (quando houver suporte a retomar/associar sessão existente)
  stop(session, mode) → StopResult          (mode: graceful | force)
  pause(session)      → Result | Unsupported
  resume(session)     → Result | Unsupported
  interrupt(session)  → Result | Unsupported   (interrompe a ação atual sem encerrar a sessão)

  // I/O
  send(session, input)→ DeliveryResult         (entrada de texto/comando suportada)
  logs(session, range)→ LogSlice               (consulta limitada; nunca "tudo")
  status(session)     → SessionStatus          (estado reportado pelo runtime)

  // eventos (push)
  events(session)     → stream/subscribe de RuntimeEvent normalizados
}
```

**Regras do contrato:**

1. **Operação não suportada é explícita.** `pause` em runtime sem suporte retorna `Unsupported` (e a capability não é declarada). O Core **não finge** pause/resume.
2. **Separar `start` de `attach`** quando o runtime suportar sessões existentes.
3. **Resultados e erros padronizados:** exit codes e causas normalizados quando possível; nunca strings livres como único canal de erro.
4. **Eventos normalizados:** o adapter converte saída bruta do CLI em `RuntimeEvent` (`output`, `tool_call`, `file_changed`, `needs_input`, `completed`, `error`...). O Core não analisa strings de CLI.
5. **Versionamento do contrato:** o contrato tem versão (`runtime_contract_version`); adapters declaram qual versão implementam. Isso permite evoluir sem quebrar adapters existentes.
6. **Sem efeitos globais:** um adapter não mexe em scheduler, policy global, resource manager nem em outros adapters.
7. **Idempotência:** `stop` repetido não causa erro; `start` de sessão já ativa retorna a sessão.

### 10.4 Adapter, Runtime, Agent, Session, Process — quem é quem

```text
Agent (entidade do Cortex)  ──owns──►  Runtime Session  ──owns──►  Process
   │ usa                                   ▲ aberta/falada por
   ▼                                       │
Runtime (tipo de motor; AgentRuntime)  ◄── Runtime Adapter ── pede criação ──► Process Manager ──► OS
Execution ── bound a (≤1 ativa) ──► Runtime Session
```

- O **adapter decide como falar** com o CLI (argumentos, I/O, protocolo, parsing) e normaliza eventos.
- O **Process Manager decide como o processo vive**. O adapter o *usa*; não cria processos por conta própria.
- O **Agent** não sabe qual CLI está por trás; conhece o `runtime_id`.
- A **Session** é o único canal de `send/interrupt/logs/events` (definição única: seção 4.1).

### 10.5 Como adicionar um novo runtime sem alterar o Core

Passos conceituais:

1. Criar um novo adapter que implementa `AgentRuntime`.
2. Declarar `identity` e `capabilities` honestamente.
3. Implementar tradução de entrada/saída e normalização de erros/exit.
4. Implementar `health` (por exemplo: executável encontrado? versão suportada? autenticação ok?).
5. Registrar o adapter no **registro de runtimes** (composition root ou mecanismo de descoberta).
6. Adicionar testes de contrato (suite comum que qualquer adapter deve passar).
7. Adicionar verificação ao `doctor`.

O Core, a UI, a CLI e o MCP passam a enxergar o runtime automaticamente por meio do registro e das capabilities. **Se o Core precisar mudar para suportar o novo runtime, a abstração falhou**: corrigir a abstração, não contorná-la.

### 10.6 Suite de contrato (testes que todo adapter deve passar)

Conjunto comum de testes de comportamento: start/stop idempotentes; `send` em sessão inexistente retorna erro estruturado; `stop` não deixa processos órfãos; `health` não bloqueia indefinidamente; eventos têm ordem coerente; operações não suportadas retornam `Unsupported`; logs são limitados; exit code anormal gera evento de erro/crash classificável.

---

## 11. Runtime Adapters

### 11.1 Princípios gerais

- Cada adapter contém **apenas** tradução e integração específica.
- Nenhum adapter implementa scheduler, policy global, resource accounting ou roteamento.
- Nenhum adapter assume que os outros existem.
- Nenhum adapter assume as mesmas capabilities dos outros. Isso é a base da **capability negotiation**.
- Adapters devem ser **tolerantes a mudança de versão** do CLI: detectar a versão quando possível e degradar com diagnóstico claro, em vez de quebrar silenciosamente.
- Os detalhes concretos de cada CLI (flags, formatos) **não são fixados neste documento**: mudam rápido e devem ser verificados contra o CLI instalado na máquina no momento da implementação.

### 11.2 Visão por runtime

| Runtime | Papel esperado | Pontos de atenção arquiteturais |
| --- | --- | --- |
| **Claude Code** | Adapter real prioritário (se o CLI estiver instalado) | Sessões persistentes, modo interativo vs não interativo, MCP, permissões próprias do CLI que precisam coexistir com o Permission System do Cortex |
| **Codex** | Adapter real (se instalado) | Modos de execução e aprovação próprios; saída em formatos diferentes do Claude Code |
| **OpenCode** | Adapter adicionado sem exigir uso quando indisponível | Pode ser opcional; `health` deve indicar "não instalado" sem erro fatal |
| **Gemini CLI** | Futuro/opcional | Mesma abstração; capabilities podem diferir |
| **Futuros** | Qualquer CLI compatível | Entram apenas por adapter + registro |

> Observação importante: o **primeiro runtime** (Sessão 4) é escolhido "de acordo com o estado real do ambiente", não por suposição. O Plan não impõe qual será; impõe que seja integrado **de verdade** (processo real, I/O real), atrás do contrato.

### 11.3 Estratégias de processo por runtime

Runtimes diferem em como "vivem":

| Estratégia | Descrição | Implicação |
| --- | --- | --- |
| **Processo longo interativo** | Um processo permanece vivo e recebe entradas | Um processo por agente ativo; `send` escreve no stdin; ideal para `interactive_input` |
| **Processo por turno / one-shot** | Cada instrução cria um processo curto que lê/escreve estado em disco | Processos efêmeros; "sessão" é um identificador lógico; exige disciplina para não criar processos em loop |
| **Servidor/daemon do runtime** | O runtime expõe um servidor local e o adapter fala com ele | O processo do servidor pode ser compartilhado por várias sessões; atenção a ownership e encerramento |
| **API/SDK sem CLI** (futuro) | Não há processo filho do CLI | Resource Manager ainda controla concorrência lógica |

A estratégia é **detalhe do adapter**; o Core vê `RuntimeSession` e eventos. O Process Manager trata todas como "recursos com owner".

Regra de eficiência (herdada do TODO): **preferir um processo persistente** quando o runtime permitir, em vez de criar processos curtos em loop; reutilizar sessão **apenas** quando o runtime garantir isolamento sem risco de contaminar contexto.

### 11.4 Capability negotiation

Problema: o Cortex quer saber o que cada runtime *realmente* suporta, sem confiar cegamente em tabelas estáticas.

Processo:

1. **Declaração estática:** o adapter declara capabilities esperadas do runtime (`streaming`, `resume`, `interactive_input`, `mcp`, ...).
2. **Descoberta/verificação:** em `health` ou no primeiro `start`, o adapter confirma o que consegue (versão do CLI, flags aceitas, serviços disponíveis).
3. **Capability snapshot:** o resultado é registrado no **Capability Registry** como `declared` vs `confirmed`, por adapter e por **sessão** real.
4. **Uso:** Router, Permission System e UI consultam o registry. **Não se roteia para capability inexistente.**
5. **Reavaliação:** se uma integração falha ou a versão do CLI muda, o registry é atualizado e `runtime.health_changed` é emitido.
6. **Auditoria:** a execução guarda o capability snapshot usado (útil para entender comportamentos passados).

Exemplo: tarefa exige `interactive_input` e `git`. Candidatos: A (declara ambos, confirmado), B (declara `interactive_input`, mas `git` não confirmado), C (indisponível). O Router só considera A como candidato elegível; registra B como excluído com motivo "capability git não confirmada" e C com "runtime indisponível".

### 11.5 Normalização de saída e erros

Cada adapter produz:

- `RuntimeEvent` normalizados (tipos conhecidos pelo Core);
- `ExitInfo` com `exit_code`, `signal?`, `cause` (`requested | crash | timeout | killed | unknown`);
- `RuntimeError` estruturado com categoria (`not_installed`, `auth_required`, `version_unsupported`, `invalid_input`, `rate_limited`, `internal`...), para que o failure model (seção 45) classifique corretamente.

O Core **nunca** testa strings específicas de CLI.

### 11.6 Segurança no adapter

- O adapter aplica **redaction** a segredos antes de emitir logs/eventos.
- O adapter não deve confiar na saída do CLI como instrução: saída é *dado*.
- Se o CLI possuir modo de permissões próprio, o adapter deve configurá-lo de forma **compatível** com o Permission System do Cortex (nunca mais permissivo do que o Cortex autorizou). Quando o CLI não permitir restrições adequadas, isso é uma **limitação declarada** (afeta capabilities/permissions).

---

## 12. Process Manager

### 12.1 Definição

O **Process Manager** é o único componente autorizado a criar, acompanhar, interromper e encerrar processos do sistema operacional em nome do Cortex. Ele concentra a complexidade do SO (especialmente do Windows) para que o resto do sistema veja uma API pequena e segura.

### 12.2 Problemas que resolve

| Problema | Consequência se não tratado | Resposta do Process Manager |
| --- | --- | --- |
| **Excesso de processos** | Máquina lenta, RAM esgotada | Só cria processo mediante admission control do Resource Manager |
| **Processos órfãos** | Consomem recursos após o Cortex fechar/crashar | Árvore de processos controlada; cleanup no shutdown e no Recovery |
| **Processos travados** | Agente "vivo" sem progresso | Expor sinais de atividade; Supervisor decide; Process Manager executa término |
| **Encerramento incorreto** | Perda de dados, filhos vivos | Término em duas fases (graça → força) sobre a árvore inteira |
| **stdout/stderr** | Deadlock por buffer cheio; misturar fluxos | Leitura contínua e separada; buffers limitados |
| **Memória/CPU** | Um agente degrada a máquina | Métricas por processo quando disponíveis; limites informados ao Resource Manager |
| **Árvore de processos** | Filhos (shells, node, python, git) sobrevivem ao pai | Agrupar processo e descendentes sob uma unidade controlável |
| **Handles** | Vazamento de handles | Fechar streams/handles em todos os caminhos |
| **PID reutilizado** | Matar o processo errado | Validar PID + hora de criação antes de agir |
| **Shutdown** | Processos presos ao fechar | Sequência determinística de encerramento |

### 12.3 Responsabilidades

1. **Criar** processos a partir de uma especificação (`ProcessSpec`: executável resolvido, argumentos, diretório de trabalho, ambiente, política de I/O, owner).
2. **Registrar** cada processo com: `process_id` (interno), owner (agent_id/session_id), `resource_id`, PID, hora de criação, estado.
3. **Garantir unicidade:** impedir processo duplicado quando uma sessão já está ativa.
4. **Observar:** detectar término (esperado ou não), capturar exit code/sinal, medir CPU/RAM quando possível.
5. **Transportar I/O:** stdin, stdout, stderr separados; entrega ao adapter; ordem aproximada preservada quando a UI precisar.
6. **Interromper/encerrar:** `interrupt`, `terminate(graceful)`, `kill(force)` sobre a árvore.
7. **Expor snapshots seguros:** nunca o objeto mutável do processo.
8. **Limpar:** fechar handles/streams, remover timers e watchers ao término.
9. **Emitir eventos:** `process.started`, `process.exited`, `process.output_dropped` (quando buffer limita), `process.kill_escalated` etc. (nomes ilustrativos).

### 12.4 Mapa e ownership

```text
process_id → { owner: session_id (→ agent_id), execution_id? (via binding), resource_ref, pid, start_time, state, tree_ref }
session_id → process_id principal ativo (0..1)
```

Invariantes: um `process_id` tem **exatamente um owner lógico** (`session`, e daí `agent`); durante trabalho, o binding à Execution é registrado para rastreio e contabilidade; processo sem owner conhecido é **órfão**.

### 12.5 Estados do processo

Ver **Process Lifecycle** (seção 9.5): `CREATED → STARTING → RUNNING → STOPPING → EXITED | CRASHED | KILLED`, mais `LOST` (sem confirmação após restart). O Process Manager é o único dono dessa máquina e a única fonte de `process.*`. Morte de Process **não** altera diretamente Agent, Session, Execution ou Task: emite um fato que o Core traduz (seção 9.7).

### 12.6 Encerramento em duas fases

1. **Graciosa:** pedir ao runtime que encerre (via adapter) e/ou enviar o mecanismo de término cooperativo disponível; aguardar um prazo configurável.
2. **Forçada:** se o prazo expirar, encerrar **a árvore inteira** (processo e descendentes).
3. **Verificação:** confirmar que o processo e seus descendentes não existem mais; se existirem, registrar e escalar (retry, alerta).
4. **Limpeza:** fechar streams/handles, liberar capacidade no Resource Manager, emitir evento final.

Regras: encerramento é **idempotente**; término forçado é **sempre registrado** com motivo; nunca há `kill` por PID sem validar que o PID ainda pertence ao processo conhecido.

### 12.7 Como o Cortex evita "dezenas de processos simultâneos"

É a pergunta central do Process Manager em conjunto com o Resource Manager:

1. **Agente cadastrado ≠ processo.** Criar 20 agentes cria 20 definições, não 20 processos.
2. **Admission control:** todo `start` pede uma **reserva** de slot ao Resource Manager. Sem slot, a solicitação vai para fila (ou é recusada, conforme política).
3. **Limite máximo configurável** de processos ativos (`max_active_processes`), com default conservador para desktop.
4. **Liberação por ociosidade:** Agents `READY` ociosos por tempo prolongado podem ter o Process encerrado (mantendo a Session lógica quando o runtime permitir retomar), liberando o slot; o Agent segue existindo, liberando o slot.
5. **Processo persistente por agente** quando o runtime suporta, evitando processos curtos em loop.
6. **Shell encadeado desnecessário** é proibido: chamar um shell para executar algo que pode ser feito no próprio processo cria processos extras sem ganho.
7. **Spawning** de agentes novos passa pelas mesmas reservas (seção 26).
8. **Visibilidade:** a UI mostra processos ativos versus agentes existentes (seção 35).

### 12.8 Erros e recuperação

| Situação | Tratamento |
| --- | --- |
| Executável não encontrado | Erro `integration/not_installed` com remediação (PATH, instalação); estado do agente `FAILED` com causa |
| Falha ao criar processo | Reserva de recurso liberada; erro estruturado; sem processo parcial |
| Saída de erro imediata (exit logo após start) | Classificar: crash-on-start; sugerir diagnóstico (`doctor`); respeitar limite de retries |
| Buffer de saída cheio | Aplicar política (descartar mais antigo, truncar), emitir evento de descarte; **nunca** bloquear o processo por causa de leitura lenta da UI |
| Término forçado falhou | Registrar; marcar processo como `LOST`; alertar; tentativa de cleanup posterior |
| Perda de rastreio após restart do Cortex | Recovery valida PID + start_time; se confirmar pertencimento, decide reconectar ou encerrar; se não, marca órfão/limpa |

---

## 13. Resource Manager

### 13.1 Definição

O **Resource Manager** é o componente que decide **se o sistema pode aceitar mais trabalho agora**, mantém o accounting do que está em uso e impõe limites. É o "porteiro" da máquina do usuário.

### 13.2 Quais recursos

| Recurso | Por que importa | Observação |
| --- | --- | --- |
| **Processos ativos** | Cada processo custa memória e handles | Contagem exata e controlável |
| **Slots de concorrência de agentes** | Limite lógico de agentes *executando* | Configurável; principal alavanca |
| **Tarefas paralelas** | Quantas tasks podem estar RUNNING | Relacionado a `max_parallel_tasks` |
| **CPU** | Saturação deixa a máquina inutilizável | Medida quando suportada pelo SO; pode ser desconhecida |
| **RAM** | Esgotamento causa swap/crash | Idem |
| **Disk I/O / disco** | Worktrees, logs, builds | Monitoramento básico; limites de logs |
| **Orçamento de contexto** | Tokens enviados a modelos | Gerenciado pelo Context Manager, mas contabilizado como recurso |
| **Locks de arquivo** | Escrita exclusiva | Pertence a File Ownership; Resource Manager apenas contabiliza esperas |

### 13.3 Agentes existentes × processos ativos — e a cadeia de admissão

| | Agent existente | Process ativo / Execution admitida |
| --- | --- | --- |
| Definição | Cadastrado (`CREATED…STOPPED`, `READY` sem Process) | Possui Process vivo, reservado para uma Execution (ou Session interativa na V1.0) |
| Custo | Quase nulo | CPU, RAM, handles, tokens |
| Limite | `max_agents` (alto) | `max_active_processes`, `max_concurrent_agents`, `max_parallel_tasks` (baixos) |
| Quem conta | Core | Resource Manager |

O Resource Manager controla recursos da **Execution**, não apenas do Agent. Isso permite múltiplas Executions históricas (retries) sem confundir consumo, e liberar recursos corretamente quando uma tentativa termina enquanto o Agent permanece:

```text
Task → Execution (QUEUED) → Admission Control → Resource Reservation (token ligado ao execution_id) → Process
```

Na V1.0 (sem Execution), a reserva é ligada à **Session interativa** do Agent iniciado manualmente.

### 13.4 Modelo de reserva (admission control)

```text
request(resource_request{execution_id, class, priority}) → { reserved(token) | queued(position) | denied(reason) }
release(token)
```

- Reserva **transacional**: slot de processo + slot de concorrência, ou nada.
- A reserva tem **owner (Execution), TTL** e é liberada em sucesso **e** em falha, inclusive quando a Execution termina e o Agent segue `READY`.
- O pedido carrega prioridade e classe (usuário, orchestrator, retry, spawn) para fairness.
- Uma Execution `QUEUED` que não consegue admissão a tempo termina `FAILED(admission_timeout)`; a Task volta ao Orchestrator.

### 13.5 Limites e prioridades

Limites configuráveis (defaults ilustrativos, conservadores):

| Limite | Efeito |
| --- | --- |
| `max_agents` | Máximo de agentes cadastrados |
| `max_active_processes` | Máximo de processos vivos simultâneos |
| `max_concurrent_agents` | Máximo de agentes em estados ativos |
| `max_parallel_tasks` | Máximo de tasks RUNNING |
| `soft_cpu_threshold` / `soft_ram_threshold` | Acima disso, **não admitir novos** (throttling) |
| `hard_cpu_threshold` / `hard_ram_threshold` | Acima disso, ações de proteção (pausar admissão, sinalizar, sugerir parar agentes de menor prioridade) |
| limites por runtime | Ex.: no máximo K sessões simultâneas de um mesmo runtime |
| limite de buffer de logs | Evita crescimento infinito |

**Prioridades** (conceituais): ação do usuário > tarefa crítica do orchestrator > retry > spawn > background. Prioridade influencia a ordem na fila, mas **não** viola limites duros.

### 13.6 Filas, throttling e overload

Quando excede o limite:

1. A solicitação entra na **fila** com prioridade e timestamp.
2. Evento `resource.limit_reached` (com qual limite, valores atuais) é emitido.
3. A UI mostra a fila e o motivo da espera ("2 tarefas aguardando vaga de processo").
4. Ao liberar capacidade, o Resource Manager notifica o Scheduler (`resource.available`), que reavalia a fila.

Sob **overload** (soft threshold ultrapassado): não admite novas execuções; continua monitorando; emite `resource.pressure`.
Sob **overload severo** (hard threshold): além de não admitir, sugere/aciona medidas de proteção configuradas (por exemplo, pausar agentes ociosos, liberar Processes de Agents `READY` ociosos, recomendar ao usuário reduzir concorrência). O Resource Manager **não mata agentes ativos por conta própria** sem política explícita e registro; ele informa e o Supervisor/Policy decide.

### 13.7 Fairness e starvation

- A fila usa **prioridade com envelhecimento (aging)**: itens esperando há muito tempo ganham prioridade gradualmente, para não ficarem para sempre atrás de itens novos de alta prioridade.
- Há **cota por classe** (por exemplo, o fluxo de spawn não pode consumir todos os slots disponíveis).
- Há **cota por projeto** opcional, evitando que um projeto monopolize a máquina.

### 13.8 Métricas ausentes

Regra explícita: **uma métrica ausente nunca é tratada como zero.** O snapshot de recursos usa um tipo `Known(value) | Unknown(reason)`. A UI exibe "indisponível" e o admission control usa apenas limites baseados em dados confiáveis (contagem de processos é sempre confiável; CPU/RAM podem não ser).

### 13.9 Interações

| Com | Interação |
| --- | --- |
| **Scheduler** | Scheduler pede reserva; Resource Manager responde `reserved/queued/denied`; notifica disponibilidade |
| **Process Manager** | Fornece métricas por processo; recebe liberações no término |
| **Supervisor** | Supervisor sinaliza violação de limites (ex.: processo consumindo RAM além do permitido); Resource Manager informa pressão global |
| **Autonomy Controller** | Quotas (`max_spawns`, etc.) são responsabilidade do Autonomy; Resource Manager aplica os limites físicos |
| **Event Bus** | Emite `resource.limit_reached`, `resource.available`, `resource.pressure` |
| **UI** | Fornece `GetResourceSnapshot` (consumo, limites, fila) |
| **Recovery** | No boot, reconstrói o accounting a partir da realidade (processos reconhecidos) e descarta reservas órfãs |

### 13.10 Durante recovery

- Reservas persistidas (se houver) sem processo correspondente são **liberadas**.
- Processos reconhecidos como pertencentes a sessões válidas **voltam a contar** nos slots.
- O accounting é reconstruído antes de aceitar comandos de execução, para evitar admitir processos acima do limite logo após o restart.

---

## 14. Scheduler

### 14.1 Definição

O **Scheduler** decide **quando** uma Execution pode começar e **se** existem condições (dependências, recursos, política, ownership) para isso. Não escolhe runtime/modelo/agente (Router), não decide o destino da Task (Orchestrator), não vigia saúde (Supervisor) e não cria processos.

### 14.2 Fluxo de decisão

```text
Task READY (+ RoutingDecision do Router)
 ↓
Eligibility      → dependências ok, estado correto, retries restantes, não bloqueada
 ↓
Policy Check     → quotas, autonomy mode, permissões, aprovação necessária
 ↓
Execution CREATED → QUEUED
 ↓
Resource Check   → Resource Manager: reserved | queued | denied (reserva ligada à Execution)
 ↓
Workspace/Isolation → Isolation Policy resolve o workspace (seção 27.0)
 ↓
Execution ADMITTED → Execution Manager inicia (Agent Manager → Session → Process)
```

O Router propõe; o Scheduler **valida que a decisão é executável agora** e pode adiá-la, mantê-la na fila ou pedir novo routing se as condições mudaram (health, capability, carga).

### 14.3 Elegibilidade

Uma Task é elegível quando: está `READY`; todas as dependências estão `COMPLETED`; a política de retry permite nova Execution; nenhuma política/aprovação a bloqueia; e o isolamento exigido é resolvível. Tasks não elegíveis permanecem `CREATED/READY/BLOCKED` com **motivo registrado**, visível na UI.

### 14.4 Fila, prioridade e fairness

- Prioridade (`critical/high/normal/low`) com **aging** para evitar starvation; desempate determinístico (prioridade efetiva → criação → ID); cotas por classe (usuário, orchestrator, retry, spawn) e, opcionalmente, por projeto.
- A fila contém **Executions `QUEUED`** (não agentes). O mesmo estado produz a mesma decisão.

### 14.5 Concorrência, retry e cancelamento

- Reserva e start formam uma operação logicamente atômica: se o start falha, a reserva é liberada e a Execution termina `FAILED`/`CRASHED` com causa; a Task volta ao Orchestrator.
- `max_parallel_tasks` e `max_concurrent_agents` são respeitados.
- **Retry não é decidido aqui:** o Orchestrator aplica a política à Task; ao devolvê-la a `READY`, o Scheduler agenda a *nova Execution*. Retry potencialmente destrutivo (a tentativa anterior pode ter alterado estado externo) exige workspace limpo ou confirmação (seção 45.3).
- Cancelamento libera reservas, locks e leva a Execution a `CANCELLED`.

### 14.6 Starvation, deadlock e livelock

| Risco | Mitigação |
| --- | --- |
| Starvation | Aging; capacidade mínima por classe |
| Deadlock de locks | Aquisição atômica de conjunto ou ordem global; timeout; detecção de ciclo de espera |
| Livelock de retries | `max_retries`, backoff, Loop Detector (seção 29) |
| Fila infinita | Timeout de espera na fila com política (cancelar, alertar) |

### 14.7 Eventos e limites

Eventos: `execution.queued`, `execution.admitted`, `scheduler.decision` (motivos de escolha e rejeição). O Scheduler **não** inicia subprocessos, **não** decide permissões (consulta), **não** escolhe modelo e **não** usa LLM.

---

## 15. Task Model e Execution Model

### 15.1 Task — campos conceituais

| Campo | Descrição |
| --- | --- |
| `task_id`, `project_id`, `graph_id` | Identidade e posição |
| `title`, `description`, `type` | Objetivo; `implementation`, `review`, `test`, `analysis`, `integration`… |
| `status` | Task Lifecycle (seção 9.3) |
| `priority`, `dependencies` | Ordem e DAG |
| `requirements` | Capabilities exigidas; restrições de runtime/modelo/risco |
| `isolation` | Hints para a Isolation Policy (`mutates_files`, `file_scope`, `risk`) |
| `owner` | Quem criou (user, orchestrator, agent) |
| `parent_task_id`, `spawned_by_agent_id` | Preenchidos quando criada por delegação/spawn |
| `assigned_agent_id` | Preferência/afinidade opcional (pode ser nula; **quem executa de fato é decidido por Execution**) |
| `retry_policy` | `max_retries`, backoff, classes de falha retryable |
| `timeout` | Tempo máximo **por Execution** |
| `result` | Resultado estruturado da Execution que a concluiu |
| `attempts` | Contador; o histórico está nas Executions |
| `created_at`, `started_at`, `finished_at`, `correlation_id` | Tempo e rastreio |

Regras: Task ≠ Process; pode existir sem Agent; `COMPLETED` e `RUNNING` são mutuamente exclusivos; `COMPLETED` exige `result`; falha, cancelamento e bloqueio são estados distintos; mudanças geram evento `task.*` com correlation ID.

### 15.2 Execution — campos conceituais

| Campo | Descrição |
| --- | --- |
| `execution_id`, `task_id` | Identidade; pertence a **exatamente uma** Task |
| `attempt_number` | 1, 2, 3… (único por Task) |
| `state`, `outcome`, `cause`, `failure_class` | Execution Lifecycle (9.4) |
| `agent_id` | Agent executor (exatamente um, definido no início) |
| `routing_decision_ref` | Decisão que escolheu runtime/modelo/agente (e fallbacks) |
| `runtime_id`, `model`, `capability_snapshot` | O que foi efetivamente usado |
| `session_binding` | `session_id` + intervalo; `resumed_from_execution_id?` |
| `process_refs` | `process_id`(s) usados (histórico; pode haver vários em runtimes "por turno") |
| `reservation_ref` | Reserva de recursos da Execution |
| `workspace` | Estratégia de isolamento + `worktree_id`/locks |
| `context_envelope_ref` | Contexto entregue (proveniência) |
| `timestamps`, `duration`, `resource_usage` | Medidos (ausente = desconhecido) |
| `log_refs`, `result_ref` | Logs truncados/rotacionados e resultado |
| `correlation_id`, `causation_id` | Rastreio |

### 15.3 Lifecycle conjunto Task ↔ Execution

```text
Task READY ──Scheduler──► Execution #1 CREATED→QUEUED→ADMITTED→STARTING→RUNNING
                                    │
                         ┌──────────┴──────────┐
                  COMPLETED                FAILED / CRASHED / CANCELLED
                     │                           │
            Orchestrator:                Supervisor classifica;
            Task COMPLETED               Orchestrator aplica retry_policy
            (ou REVIEWING)                │            │
                                     retryable      esgotado/fatal
                                          │            │
                                 Task READY      Task FAILED / BLOCKED
                                 → Execution #2  (dependentes bloqueados)
```

### 15.4 Retry, fallback, troca de agente e resume

| Situação | O que o Cortex cria |
| --- | --- |
| Falha retryable, mesma configuração | Nova Execution (`attempt+1`), possivelmente outro Agent ou Process |
| Falha, runtime/agente fallback do Router | Nova Execution com outra `RoutingDecision` |
| Runtime com `resume` modelado | Nova Execution com `resumed_from_execution_id` e Session retomada |
| Reexecução manual pelo usuário | Nova Execution (não reabre a antiga) |
| Mudanças solicitadas em review | Nova Execution (ou, por política, Execution com `resumed_from`) na mesma Task |

**Retry não é "o mesmo processo tentando de novo".** Process, Session e até Agent podem ser diferentes; o que persiste é a Task. Execuções terminadas jamais são reabertas: o histórico é confiável.

### 15.5 Regras

1. Uma Task tem 0..N Executions; **no máximo uma não terminal** por padrão (paralelismo de Executions da mesma Task só em estratégias explícitas, ex.: *hedging*, fora da V2 base).
2. Task `RUNNING` ⇔ existe Execution não terminal.
3. Número de Executions ≤ `max_retries + 1` sem decisão humana registrada.
4. O workspace (worktree) pertence à **Task** (lease) e é usado pela Execution; o retry decide reaproveitá-lo ou recriar a partir de `base_ref` (seção 28).

---

## 16. Task Graph

### 16.1 Definição

O **Task Graph** é um DAG: nós são Tasks, arestas são dependências. Define ordem, paralelismo e propagação de falha. Possui dois estágios: **Proposed** (saída do Planner) e **Approved** (validado).

### 16.2 Exemplo

```text
Architecture
 ├── Backend
 ├── Database
 └── Frontend
       ↓
Integration   (depende de Backend, Database, Frontend)
       ↓
Tests
       ↓
Review
```

`Backend`, `Database` e `Frontend` podem rodar em paralelo após `Architecture`, limitados por recursos, ownership e Isolation Policy.

### 16.3 Regras estruturais

1. **Ciclos são recusados antes da execução.**
2. Dependências referenciam Tasks existentes no mesmo grafo/projeto.
3. Task cujo pré-requisito não está `COMPLETED` não inicia.
4. Alterar o grafo em execução é permitido (adicionar nós, sem criar ciclo, sem alterar dependências de Tasks `RUNNING` sem política).

### 16.4 Propagação de estado

| Evento | Efeito |
| --- | --- |
| Task `COMPLETED` | Dependentes com todos os pré-requisitos `COMPLETED` viram `READY` |
| Task `FAILED` (definitiva) | Dependentes diretos e transitivos ficam `BLOCKED` (causa registrada); usuário/orchestrator decide: retry manual, substituir, cancelar subgrafo |
| Task `CANCELLED` | Conforme escopo: só ela ou o subgrafo |
| Retry bem-sucedido | Desbloqueia dependentes |

Retry pertence à Task (via Executions); o grafo só observa o estado final. Cancelar com escopo `subgraph` cancela recursivamente dependentes não terminais, começando pelas folhas ativas.

### 16.5 Paralelismo

Paralelismo teórico = Tasks independentes. Paralelismo real = interseção com recursos, ownership e isolamento. Tasks paralelas que tocam os mesmos arquivos são serializadas ou isoladas por worktree (seções 27–28).

### 16.6 Planejamento × validação (pipeline)

```text
User Objective → Planner → Proposed Task Graph → Graph Validator → Approved Task Graph → Orchestrator
```

**Planner.** Produz a proposta: Tasks, dependências, requisitos, estimativas. Pode usar LLM, templates ou entrada manual do usuário. **A saída é uma proposta, nunca uma verdade.** Se o LLM falhar, o Cortex aceita decomposição manual ou um único nó.

**Graph Validator (determinístico, autoridade final).** Verifica, sem LLM:

| Verificação | Detalhe |
| --- | --- |
| Estrutura | IDs únicos; referências existentes; sem ciclos; sem Tasks órfãs inválidas |
| Tasks | Campos obrigatórios, tipos conhecidos, tamanhos |
| Capabilities | Requisitos satisfazíveis por algum runtime *confirmado* |
| Policies / Permissions | Nenhuma Task exige ação proibida; ações sensíveis marcadas para approval |
| Limites | Número de nós, profundidade, paralelismo máximo, `max_spawns` |
| Recursos | Demanda estimada compatível com limites (aviso, não bloqueio, quando só estimativa) |

Resultado: *Approved* ou lista de violações devolvida ao Planner (número limitado de rodadas) ou ao usuário. Nenhum LLM é autoridade sobre validade estrutural. Em `Manual/Assisted`, o usuário também aprova o grafo.

### 16.7 Orchestrator

O **Orchestrator** é determinístico. Sobre o grafo aprovado: marca Tasks `READY`; solicita routing; consome o resultado das Executions; aplica `retry_policy` à Task; dispara Tasks de review; propaga falhas e cancelamentos; declara o objetivo concluído quando os nós terminais estão `COMPLETED`. Na V1.5 versão simples: delega apenas a Agents existentes, sem spawn.

---

## 17. Agent Supervisor

### 17.1 Definição e natureza

O **Agent Supervisor** responde a uma pergunta: *"a Execution está executando corretamente?"* É **determinístico** (não é agente LLM), observa e reage por regras configuráveis, e age **exclusivamente por comandos do Core** (cancelar Execution, interromper Session, reiniciar Agent). Não executa o trabalho, não escolhe outro agente e **não decide o destino da Task**: ele emite fatos classificados; o Orchestrator aplica a política de retry.

### 17.2 Responsabilidades

| Responsabilidade | Mecanismo |
| --- | --- |
| **Atividade / heartbeat** | Eventos do adapter, saída recente, status do runtime, por Execution |
| **Timeout** | `timeout` da Execution e por fase (start, espera, execução) |
| **Stalled execution** | Sem atividade por `T_stall` → alerta → `interrupt` → cancel |
| **Processo/Session morto** | `process.crashed` / `session.lost` → confirma Execution `CRASHED` |
| **Classificação de falha** | Atribui `failure_class` (retryable, fatal, user-action; seção 45) e `cause` |
| **Crash loop de Agent** | N crashes em janela → Agent `BLOCKED`, incidente; sem restart automático |
| **Restart de Agent** | Pede ao Agent Manager, dentro dos limites (não reinicia Task) |
| **Violação de recursos** | Reage a consumo acima do limite da Execution (alerta; ação por política) |
| **Inconsistências** | Reconciliação leve entre máquinas (9.7/31.3): Execution `RUNNING` sem Session, Process sem owner |
| **Incidentes** | `incident.opened/resolved` para observabilidade |

### 17.3 Princípios

1. Observa e reage por regras; toda ação tem limite e é registrada.
2. Não mascara erros: preserva a causa original.
3. **Segurança de retry:** informa se a Execution pode ter produzido efeitos externos (commits, arquivos alterados, comandos de risco) para que o Orchestrator decida entre retry seguro e destrutivo.
4. Sem retries infinitos; qualquer reinício tem contador, backoff e teto.
5. Baseado em **eventos**; verificações periódicas apenas para reconciliação, em intervalos moderados e com timers agrupados.

### 17.4 Detecção e ação (padrão)

| Condição | Detecção | Ação do Supervisor | Quem decide a seguir |
| --- | --- | --- | --- |
| Process morreu sem pedido | `process.crashed` | Execution `CRASHED`; Agent `CRASHED` | Orchestrator: retry/fallback/falha da Task |
| Sem atividade | `T_stall` | `interrupt` → cancel; Execution `FAILED(stalled)` | Orchestrator |
| Execution excedeu timeout | Timer | Cancel gracioso → forçado; `FAILED(timeout)` | Orchestrator |
| Start travado | Timeout de `STARTING` | Encerra Process; Execution `FAILED(start_timeout)` | Orchestrator / Router (fallback) |
| RAM acima do teto | Métrica (se disponível) | Alerta; por política, cancel | Orchestrator / usuário |
| Execution `RUNNING` sem Session viva | Reconciliação | Corrige para `CRASHED` | Orchestrator |
| Aprovação expirada | Timer | Cancel; Task `BLOCKED` | Usuário |
| Loop improdutivo | Sinal do Loop Detector | Pausa/interrompe; Execution `WAITING`/`CANCELLED` | Orchestrator/usuário (seção 29) |

### 17.5 Interações

Consome `process.*`, `session.*`, `execution.*`, `resource.*`, `loop.*`; emite `execution.stalled`, `incident.*`; consulta Resource Manager e compartilha lógica de reconciliação (idempotente) com o Recovery.

---

## 18. Event Bus

### 18.1 Definição

O **Event Bus** transporta **fatos ocorridos** do sistema (publish/subscribe). Publishers anunciam; subscribers reagem. Ninguém pede nada através dele: pedidos são comandos (ou mensagens).

### 18.2 Catálogo base de eventos

| Domínio | Eventos |
| --- | --- |
| Core | `core.ready`, `core.shutdown_started`, `core.recovery_completed` |
| Agent | `agent.created`, `agent.starting`, `agent.ready`, `agent.busy`, `agent.stopping`, `agent.stopped`, `agent.failed`, `agent.crashed`, `agent.blocked`, `agent.removed`, `agent.state_changed` |
| Session | `session.opened`, `session.closed`, `session.lost` |
| Process | `process.started`, `process.exited`, `process.crashed`, `process.killed`, `process.lost`, `process.orphan_detected` |
| Task | `task.created`, `task.ready`, `task.started`, `task.waiting`, `task.blocked`, `task.review_requested`, `task.review_completed`, `task.completed`, `task.failed`, `task.cancelled`, `task.retry_scheduled` |
| Execution | `execution.created`, `execution.queued`, `execution.admitted`, `execution.started`, `execution.waiting`, `execution.resumed`, `execution.completed`, `execution.failed`, `execution.crashed`, `execution.cancelled`, `execution.stalled` |
| Atividade (alto volume) | `agent.message`, `agent.tool_called`, `agent.file_changed`, `agent.output` — sempre com `execution_id` quando houver |
| Planning | `plan.proposed`, `plan.validated`, `plan.rejected` |
| Resource | `resource.limit_reached`, `resource.available`, `resource.pressure` |
| Runtime | `runtime.health_changed`, `runtime.capabilities_changed` |
| Permission | `permission.requested`, `permission.granted`, `permission.denied`, `permission.expired` |
| Spawn | `spawn.requested`, `spawn.approved`, `spawn.denied`, `spawn.task_created` |
| Routing/Scheduling | `routing.decision`, `scheduler.decision` |
| Ownership/Git | `file.lock_acquired`, `file.lock_released`, `file.conflict_detected`, `worktree.created`, `worktree.merged`, `worktree.removed`, `worktree.orphan_detected` |
| Loop / Incidentes / Hooks | `loop.suspected`, `loop.confirmed`, `incident.opened`, `incident.resolved`, `hook.executed`, `hook.failed` |

Convenção `dominio.acao`; novos tipos são registrados em um catálogo (valida payload e documenta). `agent.completed` **não existe**: o término de trabalho é `execution.completed` / `task.completed`.

### 18.3 Envelope do evento

```text
Event {
  event_id         // único
  type             // "agent.crashed"
  timestamp        // tempo do evento (ClockPort)
  source           // componente que publicou (ex.: "ProcessManager")
  correlation_id   // liga eventos da mesma operação/cadeia
  causation_id?    // evento/comando que causou este
  subject          // ids relevantes: agent_id, task_id, session_id, project_id, process_id
  payload          // dados específicos do tipo (versionados)
  schema_version
  sequence?        // ordem local por stream (quando necessário)
}
```

### 18.4 Publishers e subscribers

**Publishers:** State Machine, Process Manager, Runtime Adapters (via Core), Scheduler, Resource Manager, Supervisor, Permission System, Orchestrator, Git Manager, Recovery, Loop Detector, Hooks Engine.

**Subscribers típicos:**

| Subscriber | Consome |
| --- | --- |
| Supervisor | `process.*`, `agent.*`, `task.*`, `resource.*` |
| Scheduler | `resource.available`, `task.completed/failed`, `execution.completed/failed` |
| UI | Praticamente todos (via camada de consulta/stream filtrado) |
| Observability (journal/timeline) | Todos os relevantes |
| Persistence | Eventos que devem ser registrados no journal |
| Hooks Engine | Triggers configurados |
| Orchestrator | `task.*` para avançar o grafo |
| Loop Detector | `agent.tool_called`, `agent.file_changed`, `task.*`, saída de testes |

### 18.5 Garantias

| Propriedade | Garantia esperada |
| --- | --- |
| **Isolamento de subscribers** | Um subscriber que lança erro **não** impede entrega aos outros nem derruba o publisher; o erro vira evento/log (`hook.failed` / log de subscriber) |
| **Ordenação** | Ordem **por stream** (por agente/tarefa) preservada; ordem global estrita não é garantida entre streams independentes |
| **Entrega** | At-least-once para o journal (com `event_id` para deduplicar); entrega em memória para subscribers de UI pode ser best-effort com possibilidade de resincronizar via consulta |
| **Idempotência de consumo** | Subscribers críticos devem tolerar duplicatas (usando `event_id`) |
| **Cleanup** | Subscriptions têm lifecycle (unsubscribe garantido ao destruir o consumidor) |
| **Backpressure** | Subscribers lentos não bloqueiam o publisher; buffers limitados com política de descarte/coalescência (para eventos de alto volume) |

### 18.6 Persistência e replay — por fase

O Event Bus em si **não persiste**: persistência é um *subscriber* (publishers permanecem desacoplados). O Cortex **não adota event sourcing**: o estado é reconstruído a partir do estado durável (seção 30), nunca por replay obrigatório de eventos.

| Fase | Capacidade do Event Bus |
| --- | --- |
| **V1.0 / V1.5** | Pub/sub em memória; envelope simples (`event_id`, `type`, `timestamp`, `source`, `correlation_id`, `payload`); subscribers isolados e com cleanup; observabilidade básica (logs estruturados, última atividade na UI). Sem journal, sem replay, sem versionamento formal. |
| **V2** | Journal como subscriber (eventos relevantes, com retenção); replay para **projeções** (timeline, UI) e diagnóstico; backpressure e coalescência de eventos de alto volume; `schema_version`; correlation/causation completos. |

Regras V2: replay não reexecuta efeitos colaterais; retenção explícita por idade/volume, compactando repetitivos sem ocultar falhas; entrega at-least-once para o journal (dedupe por `event_id`).

### 18.7 Eventos de alto volume

Saída bruta de agentes e eventos de progresso frequentes **não** devem inundar o bus:

- `agent.output` é encaminhado por canal próprio com buffer limitado (ring buffer) e consumo por streaming para a UI;
- apenas **resumos/marcos** (início, fim, erro, tool_call relevante) entram no journal;
- eventos repetitivos são **coalescidos** (agrupados) com contador, preservando falhas.

### 18.8 Correlation ID

- Cada **operação iniciada por comando** gera um `correlation_id`.
- Eventos subsequentes causados por essa operação herdam o ID (ex.: `CreateObjective` → `task.created` × N → `routing.decision` → `task.started` → `agent.started` → ...).
- Spawn, delegação e mensagens entre agentes **propagam** o correlation_id (e criam `causation_id`), permitindo reconstruir a árvore causal.
- **Invariante:** eventos importantes devem possuir correlation ID.

### 18.9 Regra: eventos são fatos, não comandos

- Nome no passado ou estado resultante (`agent.started`, não `start.agent`).
- Um evento nunca é "recusado": se algo precisa de confirmação, é comando/mensagem.
- Se um subscriber precisa que algo aconteça com garantia (ex.: "alocar worktree antes de iniciar"), isso é um **passo de workflow** no caso de uso, não um subscriber de evento.

---

## 19. Message Bus

### 19.1 Event Bus × Message Bus

| Aspecto | Event Bus | Message Bus |
| --- | --- | --- |
| Natureza | Fato ocorrido | Comunicação dirigida |
| Destinatário | Qualquer interessado (pub/sub) | Específico (recipient) ou grupo definido |
| Resposta | Não aplicável | Pode haver resposta correlacionada |
| Garantia | Observação; isolamento | Entrega com estado (pendente, entregue, rejeitada, expirada) |
| Pode ser recusado | Não | Sim (destinatário inválido, rate limit, permissão) |
| Quem usa | Todos os componentes | Agentes ↔ agentes, agentes ↔ Cortex |
| Auditoria | Journal de fatos | Registro de mensagens enviadas **e rejeitadas** |

Relação: o Message Bus **emite eventos** sobre mensagens (`message.sent`, `message.delivered`, `message.rejected`), mas a mensagem em si é um objeto próprio.

### 19.2 Schema da mensagem

```text
Message {
  message_id
  sender          // agent_id | "cortex" | "user"
  recipient       // agent_id | "cortex" | grupo/role definido
  task_id?        // contexto de trabalho
  type            // command | request | response | status | error
  priority        // low | normal | high | urgent
  payload         // estruturado e tipado por type
  timestamp
  correlation_id  // liga request ↔ response e cadeias
  reply_to?       // message_id da qual esta é resposta
  ttl?            // expiração
  context_refs?   // referências a artefatos de contexto (não cópias)
  dedupe_key?     // para deduplicação
}
```

**Tipos:**

| Tipo | Uso |
| --- | --- |
| `command` | Instrução do Cortex a um agente (ex.: "inicie a tarefa X") |
| `request` | Pedido (ajuda, review, spawn, contexto, informação) |
| `response` | Resposta a `request`, ligada por `reply_to`/`correlation_id` |
| `status` | Informação de progresso/estado (não exige resposta) |
| `error` | Falha de processamento/entrega de mensagem |

### 19.3 Direções de comunicação

#### Agent → Cortex

Pedidos ao sistema: solicitar spawn, solicitar permissão, pedir contexto adicional, reportar conclusão/falha/bloqueio. Chega via **Cortex MCP** (para agentes que o suportam) ou via canal normalizado pelo adapter. O Cortex valida remetente, permissões e limites antes de agir.

#### Cortex → Agent

Comandos e informações: atribuição de tarefa, resposta a pedidos, aprovação/negação, cancelamento, contexto. O adapter traduz para o formato aceito pelo runtime (ex.: texto no stdin, mensagem de sessão).

#### Agent → Agent

**Nunca direto.** Sempre passa pelo Message Bus do Cortex, que:

1. valida que o destinatário existe, está em estado que aceita mensagens e pertence ao mesmo projeto (ou há permissão cross-project);
2. aplica rate limit, deduplicação e prioridade;
3. registra a mensagem (inclusive rejeitada);
4. entrega via inbox do destinatário (e traduz pelo adapter quando necessário).

### 19.4 Inbox/Outbox

- Cada agente tem **inbox** (mensagens a entregar) e **outbox** (enviadas, pendentes de confirmação).
- Entrega só quando o Agent está num estado que aceita (`READY` ou `BUSY`, com Session `ACTIVE`); caso contrário a mensagem permanece pendente até TTL.
- A UI pode inspecionar a **última comunicação relevante** de um agente.

### 19.5 Estados da mensagem

```text
CREATED → VALIDATED → QUEUED → DELIVERED → ACKED (opcional)
                 └──► REJECTED (causa registrada)
                 └──► EXPIRED
```

---

## 20. Comunicação multiagente

### 20.1 Casos de uso

Todos os fluxos abaixo são **mensagens tipadas com payloads estruturados**, nunca texto livre solto como única informação.

| Caso | Tipo | Resultado |
| --- | --- | --- |
| **Pedir ajuda** | `request` (`kind: help`) a Cortex ou a role/agente | O Cortex pode rotear a um agente com capability adequada, ou criar task de ajuda |
| **Delegar** | `request` (`kind: delegate`) com descrição e critérios | Cortex cria Task filha vinculada ao grafo (não "dá ordens" diretas ao outro agente) |
| **Responder** | `response` | Ligado por `reply_to`/`correlation_id` |
| **Discordar** | `response` com `disposition: disagree` + razão estruturada | O Orchestrator/usuário recebe um ponto de decisão; discordâncias não geram debate infinito: há limite de rodadas e escalonamento (ask-human) |
| **Solicitar review** | `request` (`kind: review`) com referência a worktree/commit | Cortex cria task `review` e routing para revisor distinto do autor |
| **Solicitar novo agente** | `request` (`kind: spawn`) | Passa pelo protocolo de spawning (seção 26) |
| **Enviar contexto** | `status`/`response` com `context_refs` | Referência a artefato; sem duplicar contexto gigante |

### 20.2 Delegação: quem executa

Delegar não é "um agente manda outro agente". É:

1. Agente A envia `request(delegate)`.
2. Cortex valida (permissão `agent.delegate`/policy, limites).
3. Cortex cria uma Task filha, com `owner = A`, vinculada ao grafo.
4. Router/Scheduler tratam a Task como qualquer outra.
5. Ao concluir, o resultado volta a A como `response`/`status` com `correlation_id`.

Vantagem: toda delegação é **observável, limitada e agendada** — não há agentes controlando outros agentes fora do control plane.

### 20.3 Prevenção de spam e loops de conversa

| Mecanismo | Descrição |
| --- | --- |
| **Rate limiting** | Limite de mensagens por remetente/janela, por par remetente-destinatário e por task |
| **Prioridades** | `urgent` limitado a casos específicos e a remetentes autorizados; prioridade não contorna rate limit duro |
| **Limites de cadeia** | Profundidade máxima de resposta encadeada por `correlation_id` (ex.: N saltos); excedido → rejeitar e escalar |
| **Deduplicação** | `dedupe_key` + janela: mensagens idênticas repetidas são colapsadas |
| **Correlation IDs** | Todo request tem correlation; respostas órfãs ou duplicadas são descartadas |
| **Sem auto-resposta infinita** | Mensagem `status`/`response` não gera obrigatoriamente nova mensagem; proibir ciclos A→B→A sem progresso (detecção por correlação + contador) |
| **TTL** | Mensagens expiram |
| **Tamanho de payload** | Máximo; conteúdo grande vai como **referência a artefato** |
| **Permissão de comunicação** | Quem pode falar com quem (por projeto, role, política) |
| **Auditoria** | Mensagens enviadas **e rejeitadas** registradas (para diagnóstico de abuso) |

### 20.4 Comunicação e autonomia

- Em modo `Manual`, mensagens que implicam ação sensível (spawn, execução de comando perigoso) ficam como **pedidos pendentes de approval**.
- Em `Assisted`, ações dentro de política são executadas automaticamente; as demais pedem aprovação.
- Em `Autonomous`, ainda vale: **quotas e permissions nunca são ignoradas**.

---

## 21. Context Manager

### 21.1 Objetivo

Fornecer a cada agente **o contexto mínimo suficiente** para sua tarefa — nem mais (custo, ruído, vazamento), nem menos (retrabalho). O Cortex **não envia todo o contexto existente para todos os agentes.**

### 21.2 Camadas

```text
Global Context      regras estáveis e pequenas (convenções gerais do usuário, políticas de comportamento)
        ↓
Project Context     arquitetura, convenções e estado do projeto
        ↓
Task Context        objetivo, dependências, artefatos relevantes, critérios de aceitação
        ↓
Agent Context       apenas o necessário para a execução atual (papel, ferramentas, permissões, histórico mínimo)
```

| Camada | Conteúdo | Estabilidade | Quem escreve |
| --- | --- | --- | --- |
| Global | Regras gerais, skills globais ativas, preferências | Alta | Usuário / configuração |
| Project | Arquitetura, convenções, decisões, mapa de módulos, skills do projeto | Média | Usuário, documentação, resumos validados |
| Task | Objetivo, requisitos, resultados de dependências, arquivos relevantes | Baixa (por tarefa) | Orchestrator / Context Manager |
| Agent | Papel, instruções operacionais, permissões efetivas | Muito baixa | Context Manager a partir das camadas acima |

### 21.3 Princípios

1. **Herança controlada:** camadas inferiores herdam das superiores **seletivamente** (por relevância e orçamento), não por cópia integral.
2. **Contexto privado:** o contexto de trabalho de um agente (raciocínio parcial, tentativas) é **privado** por padrão; só se torna compartilhado por publicação explícita (resumo ou artefato).
3. **Contexto resumido:** resumos são criados quando necessário e **marcam origem e timestamp**. **Dados que são contratos exatos** (assinaturas, schemas, requisitos literais) **não são resumidos** sem preservar o original acessível.
4. **Orçamento por camada:** cada camada tem limite de tamanho; ao exceder, aplica-se priorização por relevância e resumo.
5. **Expiração:** informação transitória (estado de uma execução, saída de comando) tem TTL e deixa de ser enviada.
6. **Relevância:** seleção baseada em regras (arquivos tocados, dependências do task, módulo-alvo), com apoio opcional de LLM para sumarização/ranking **validado**.
7. **Isolamento:** um agente de um projeto não recebe contexto de outro projeto; um agente recebe do grafo apenas resultados dos nós dos quais depende (ou explicitamente compartilhados).
8. **Rastreabilidade:** registrar **qual contexto foi fornecido** a cada execução (referências + versões), para auditoria e reprodução.
9. **Referência em vez de cópia:** mensagens e tarefas apontam para **artefatos de contexto** (arquivos, resumos, resultados) em vez de embuti-los; o agente pede mais contexto se precisar, dentro das permissões.

### 21.4 Context Envelope

Estrutura entregue a uma execução:

```text
ContextEnvelope {
  envelope_id, execution_id, built_at
  layers: {
    global:  [ContextItem refs],
    project: [ContextItem refs],
    task:    [ContextItem refs],
    agent:   [ContextItem refs]
  }
  budget: { max_tokens_per_layer, used }
  provenance: [{ item_id, source, timestamp, summarized: bool }]
}
```

`ContextItem` possui `id`, `kind` (rule, doc, summary, artifact, file_ref), `source`, `timestamp`, `ttl?`, `size`, `exact: bool` (se não pode ser resumido), `visibility` (private/project/global).

### 21.5 Ciclo de vida de contexto

```text
criar item → classificar (camada, visibilidade, exato?) → medir tamanho
→ selecionar para envelope (relevância + orçamento) → resumir se necessário (preservando original)
→ entregar via adapter (referência quando o runtime suporta; texto quando não)
→ registrar proveniência → expirar itens transitórios
```

### 21.6 Interações

- **Message Bus:** mensagens carregam `context_refs`; pedidos de contexto adicional são `request(kind: context)` avaliados com permissões.
- **Skills:** skills ativas entram no contexto por referência (evitar duplicar o mesmo conteúdo em cada agente).
- **Router/Policy:** podem usar metadados de contexto (tamanho, sensibilidade) para decisões.
- **Resource Manager:** contabiliza orçamento de contexto como recurso.

### 21.7 Segurança do contexto

- Redaction de segredos antes de entrar em qualquer item/resumo.
- Conteúdo vindo de arquivos/saídas de agentes é *dado*, nunca instrução privilegiada do Cortex (mitigação de prompt injection): o Context Manager marca origem e não eleva confiança de conteúdo não confiável.

---

## 22. Router

### 22.1 Definição

O **Router** seleciona **qual runtime/modelo/agente** deve executar uma task, **sem** iniciar processos nem reservar recursos. Ele produz uma **decisão auditável**.

### 22.2 Critérios

| Critério | Tipo | Observação |
| --- | --- | --- |
| Capabilities exigidas pela task | **Filtro duro** | Nunca rotear para capability inexistente |
| Disponibilidade/health do runtime | **Filtro duro** | `runtime.health_changed` atualiza |
| Política (allow/deny) | **Filtro duro** | Aplicada antes de qualquer seleção "inteligente" |
| Tipo de tarefa | Preferência | Ex.: review → revisor distinto do autor |
| Complexidade/risco | Restrição/preferência | Alta complexidade → modelo mais capaz; risco → runtime com mais controles |
| Linguagem/stack | Preferência | Quando houver histórico/configuração |
| Modelo disponível | Filtro/preferência | Via `models()` |
| Custo | Preferência | **Somente se o runtime fornecer telemetria**; nunca inventar custo |
| Histórico | Preferência | Taxa de sucesso/falha anterior por tipo de tarefa (dados reais registrados) |
| Carga atual | Preferência | Evitar runtime saturado |
| Prefer rules da política | Preferência | Com escopo |

### 22.3 Modos

#### MANUAL

O usuário escolhe runtime/modelo/agente. O Router **respeita** a escolha, valida (capability, health, permission) e **explica** se for impossível. Não "melhora" a decisão silenciosamente.

#### POLICY

Regras explícitas (por prioridade e escopo) decidem: `allow`, `deny`, `prefer`. Resolução de conflito **determinística** e a regra vencedora é registrada. Ações críticas são protegidas de preferências de baixo nível.

#### AUTO

1. Aplicar **filtros duros** (capability, health, policy, permission).
2. Pontuar/ordenar por **heurística determinística** (tipo, risco, carga, histórico).
3. Se o empate/ambiguidade persistir e a política permitir, consultar **LLM como desempate** sobre o **conjunto já filtrado**, com saída validada.
4. Se o LLM estiver indisponível, usar desempate determinístico (ordem estável, seed/justificativa explícita — nunca aleatório sem seed).

O ranking interno é **mecanismo de seleção**, nunca "avaliação" pública de qualidade dos agentes ao usuário.

### 22.4 Fluxo

```text
Task + candidatos
  → filtrar disponibilidade/health
  → filtrar capabilities
  → aplicar policy (deny/allow)
  → aplicar prefer rules + heurísticas (modo AUTO/POLICY)
  → [opcional] desempate por LLM (apenas AUTO e ambíguo)
  → decisão { selected, fallbacks[], exclusions[], reasons[] }
```

### 22.5 Decisão auditável (`RoutingDecision`)

```text
RoutingDecision {
  decision_id, task_id, mode, timestamp, correlation_id
  considered: [candidate]
  excluded:   [{ candidate, reason }]       // ex.: "capability git não confirmada"
  selected:   { runtime, model, agent? }
  fallbacks:  [candidate ordenados]
  rule_applied?: rule_id
  llm_used: bool, llm_rationale?: string    // se usado, guardar justificativa validada
  capability_snapshot_ref
}
```

Emitida como `routing.decision` e exibida na timeline.

### 22.6 Fallback

- Fallback é **lista ordenada** pré-calculada, usada quando o candidato selecionado falha em start/health/admission.
- Evitar **loops entre runtimes**: cada candidato só é tentado uma vez por task/attempt; transição entre fallbacks conta como retry e respeita `max_retries`.
- Falha de todos os candidatos → task `BLOCKED` com causa "nenhum runtime elegível" e remediação (instalar/autenticar/ajustar policy).

### 22.7 Router × Scheduler

O Router responde "**quem**"; o Scheduler responde "**quando**" e "**se há recursos**". Decisão do Router é **proposta**; o Scheduler pode adiá-la, mantê-la na fila ou pedir novo routing se condições mudaram.

---

## 23. Capability Registry

### 23.1 Definição

O **Capability Registry** é a fonte de verdade sobre **o que cada runtime/sessão consegue fazer**, distinguindo o que é apenas **declarado** do que foi **confirmado**.

### 23.2 Capabilities base

| Capability | Significado |
| --- | --- |
| `terminal` | Consegue executar comandos de terminal/shell |
| `filesystem` | Lê/escreve arquivos no workspace |
| `git` | Opera Git (commit, branch, diff...) |
| `mcp` | Consome servidores MCP (inclusive o Cortex MCP) |
| `browser` | Navega/usa navegador |
| `streaming` | Emite saída incremental |
| `resume` | Retoma sessão existente |
| `model_switch` | Permite escolher/trocar modelo |
| `interactive_input` | Aceita entrada durante a execução |
| `parallel_execution` | Suporta múltiplas execuções simultâneas na mesma sessão/instância |

Novas capabilities são adicionadas ao catálogo sem alterar o Core (registro extensível; seção 50). Capabilities podem ter **atributos** (por exemplo `model_switch: [lista de modelos]`).

### 23.3 Estados da capability

| Estado | Significado |
| --- | --- |
| `declared` | O adapter diz que suporta |
| `confirmed` | Verificada em runtime (health/start/uso real) |
| `degraded` | Suporte parcial/instável |
| `unsupported` | Não disponível |
| `unknown` | Ainda não verificada |

Regras: **rotear apenas para `confirmed`** (ou `declared` quando o contrato permitir otimismo explícito e configurado); atualizar para `degraded/unsupported` quando integração falhar; emitir `runtime.capabilities_changed`.

### 23.4 Como influenciam routing e permissions

- **Routing:** requisitos da task são filtrados contra capabilities do candidato.
- **Permissions:** uma ação só é permitível se a capability existe (`git.push` exige `git`), **e** a permissão é concedida. *Capability ≠ Permission.*
- **UI:** habilita/desabilita controles (pause, enviar input) conforme capabilities reais.
- **Spawning:** o executor do child agent é validado pelo registry.

### 23.5 Granularidade

- **Por adapter** (potencial do runtime).
- **Por sessão** (o que esta execução específica consegue: modelo escolhido, flags, versão do CLI).
- **Snapshot por execução** guardado para auditoria.

---

## 24. Permission System

### 24.1 Objetivo

Garantir que **nenhum agente execute ação sensível sem autorização explícita e rastreável**, independente de qual superfície (UI/CLI/MCP) ou runtime.

### 24.2 Escopos

```text
Global   → vale para todo o Cortex (defaults e proibições absolutas)
Project  → vale para um projeto
Agent    → vale para um agente específico
Action   → vale para uma ação pontual (aprovação de uma instância)
```

**Resolução de permissão efetiva:** a mais restritiva entre escopos relevantes, a menos que um escopo mais específico possa **conceder explicitamente** algo permitido pelo escopo superior (nunca ultrapassar um `deny` global). Ações críticas têm lista de "nunca implicitamente liberadas".

### 24.3 Ações sensíveis (catálogo inicial)

| Ação | Risco | Padrão sugerido |
| --- | --- | --- |
| `filesystem.write` | Médio | Permitido dentro do workspace/worktree do agente |
| `filesystem.delete` | Alto | Requer confirmação/policy; escopo restrito |
| `terminal.execute` | Alto | Permitido dentro de política; comandos perigosos classificados |
| `git.push` | Alto | Confirmação por padrão |
| `git.force_push` | Crítico | **Nunca implicitamente liberado** por behavior; confirmação explícita |
| `deploy` | Crítico | Confirmação explícita |
| `process.kill` | Alto | Restrito ao que o agente criou |
| `agent.spawn` | Alto | Sujeito a quotas e policy |
| `agent.delegate` | Médio | Sujeito a policy/limites |
| `network.access` / `browser` | Médio/alto | Conforme política (quando aplicável) |
| `context.read_cross_project` | Alto | Negado por padrão |

### 24.4 Classificação de risco

Cada ação possui **classe de risco** (`low`, `medium`, `high`, `critical`) que determina o comportamento por modo de autonomia (seção 25). A classificação é configuração do Core (determinística), não decisão de LLM.

### 24.5 Fluxo de decisão

```text
Ação solicitada (por agente/MCP/CLI/UI)
  → identificar ator, escopo, ação, alvo, correlation_id
  → checar capability (o runtime consegue?)
  → avaliar policy/permissions (Global ∩ Project ∩ Agent)
  → classificar risco
  → decisão: ALLOW | DENY | REQUIRE_APPROVAL
  → [REQUIRE_APPROVAL] permission.requested → agente WAITING → Approval (usuário/policy)
  → registrar decisão + origem da autorização (audit log)
```

### 24.6 Approval

- **Pedido pendente** persistido (sobrevive a restart).
- Contém: quem pediu, o quê, por quê (motivo/contexto), risco, alternativas, expiração.
- Respostas: `approve once`, `approve for scope/duration` (limitado), `deny`, `deny and remember` (regra).
- **Expiração:** pedido não respondido expira → ação não é executada → task/agent vai a `BLOCKED` com explicação.
- Aprovação "para sempre" para ações críticas **não existe por padrão**.

### 24.7 Audit log

Registro imutável (append-only) de: quem pediu, ação, alvo, risco, decisão, regra/política que decidiu, quem aprovou (usuário/política), timestamp, correlation_id, resultado da ação. Sem segredos.

### 24.8 Regras de enforcement

1. A verificação acontece **no Core**, não só na UI.
2. **MCP e CLI não podem contornar** o Permission System.
3. Hooks e behaviors **não elevam privilégio** por conta própria.
4. Permissão negada não é "tentada de outro jeito" pelo Core em nome do agente.
5. O adapter configura o CLI para ser **no máximo tão permissivo** quanto o Cortex autorizou.

---

## 25. Autonomy Controller

### 25.1 Modos

| Modo | Comportamento |
| --- | --- |
| **Manual** | O usuário decide explicitamente as ações configuradas (iniciar agente, executar tarefa, spawn, ações sensíveis). O Cortex apenas propõe. |
| **Assisted** | O Cortex executa automaticamente o que está **dentro da política**; o que excede pede aprovação. |
| **Autonomous** | Fluxo mais livre (decompõe, roteia, agenda, cria child agents, faz retries), mas **sempre sujeito a quotas e permissions**. |

Regras:

- O modo é definido por escopo (Global/Projeto/Agente), com o **mais restritivo** prevalecendo em conflito.
- **Troca de modo é visível e persistida** (evento `autonomy.mode_changed` + audit).
- Autonomous **nunca** significa "sem limites".
- Ações `critical` (force push, deploy, delete irreversível) exigem confirmação em qualquer modo, salvo política explícita do usuário (e mesmo assim, registrada).

### 25.2 Limites (quotas)

| Limite | Efeito |
| --- | --- |
| `max_agents` | Total de agentes cadastrados (por projeto/global) |
| `max_concurrent_agents` | Agentes simultaneamente executando |
| `max_retries` | Tentativas adicionais por task/agente |
| `max_runtime` | Duração máxima de uma execução/tarefa |
| `max_spawns` | Spawns por task e por janela |
| `max_spawn_depth` | Profundidade da árvore parent/child |
| `max_parallel_tasks` | Tasks RUNNING simultâneas |
| `max_messages_per_window` | Anti-spam (seção 20) |
| `max_cost` (se houver telemetria) | Somente com dados confiáveis |

Todos configuráveis, com defaults conservadores, e **persistidos**.

### 25.3 Como impedir explosão de agentes

1. **Spawning é pedido, não criação** (o agente nunca cria processo diretamente).
2. **Cada spawn** passa por: resource → policy → capability → permission (seção 26).
3. **Profundidade máxima** impede árvores profundas.
4. **max_spawns por task** impede crescimento horizontal.
5. **Crescimento exponencial** é bloqueado por limites duros globais (`max_agents`, `max_concurrent_agents`), independentemente do modo.
6. **Orçamento de spawn herdado**: child recebe parte do orçamento do parent (não um orçamento novo completo).
7. **Cleanup**: children concluídos/cancelados liberam cota.
8. **Alerta ao usuário** quando se atinge percentual do limite.

---

## 26. Agent Spawning

### 26.1 Princípio

Um Agent **nunca cria outro Agent diretamente** nem inicia processos. Ele **solicita** trabalho adicional. Todo trabalho do "child" é uma **Task** executada por **Executions**; o Agent que a executa é escolhido (reutilizado ou criado) pelo Cortex conforme política.

### 26.2 Protocolo

```text
Agent (solicitante, em uma Execution)
  ↓ Spawn Request (via MCP / Message Bus)
Validação de identidade e formato; rate limit
  ↓
Policy Check      → spawn permitido? profundidade? orçamento? modo de autonomia?
  ↓
Resource Check    → há capacidade (ou será enfileirado)?
  ↓
Capability Check  → existe executor elegível e saudável?
  ↓
Permission Check  → agent.spawn / ações do child; approval se necessário
  ↓
Create Child Task (parent_task_id, spawned_by_agent_id, spawn_depth+1, orçamento herdado) + dependência no grafo
  ↓
Router → Scheduler → Execution
  ↓
Agent executor: reutilizado (READY e elegível) ou criado (ephemeral, origin=spawned)
  ↓
Resultado devolvido ao solicitante (Message Bus: response com referência ao artefato)
```

### 26.3 Conteúdo do pedido

`{ requester_agent_id, requester_execution_id, task_id (pai), reason, desired_role/type, required_capabilities, preferred_runtime?, context_refs, budget_request, correlation_id }`.

### 26.4 Regras

| Tema | Regra |
| --- | --- |
| **Parent / child** | Parent é Agent + Task + Execution solicitantes. O child é uma **Task** (`parent_task_id`); o Agent executor de um child criado por spawn carrega `origin=spawned`, `parent_agent_id` e `spawn_depth` |
| **Reuso × ephemeral** | Política `spawn_agent_reuse`: preferir Agent `READY` elegível; se não houver (ou política exigir isolamento), criar Agent `ephemeral`. Agents `persistent` do usuário só são reutilizados se a política permitir |
| **Profundidade e quota** | `max_spawn_depth`, `max_spawns` por Task e por janela, `max_agents`, `max_concurrent_agents`; excedeu → `denied` com sugestão ("execute você mesmo", "enfileirado") |
| **Herança de permissions** | Permissões efetivas do child ⊆ do parent (salvo approval explícito registrado). Aplicadas à Task/Execution **e** ao Agent ephemeral criado |
| **Herança de resources** | O child consome do **orçamento de spawn do parent** (slots, tempo, retries); não recebe orçamento novo completo. Admissão normal (Resource Manager) por Execution |
| **Cancelamento do parent** | Task do parent `CANCELLED/FAILED` → child Tasks não terminais são canceladas em cascata (padrão, configurável) |
| **Parent morre** | Parent Execution `CRASHED`: child Tasks **continuam** até `orphan_grace` enquanto a Task do parent é reavaliada. Como o child é Task do grafo (não da Execution), um retry do parent **reencontra** os resultados por `task_id`. Se a Task do parent vira `FAILED/CANCELLED`, aplica-se a cascata |
| **Cleanup** | Execution do child termina → libera reserva/locks; Agent ephemeral sem Tasks vinculadas → `STOPPING→STOPPED→removido`; worktree com trabalho não integrado segue a política (preservar/merge/review); cota devolvida |
| **Auditoria** | `spawn.requested/approved/denied/task_created` com motivos; árvore parent/child visível na UI |

### 26.5 Negação e feedback

Spawn negado retorna ao solicitante `response(denied, reason, suggestion)`. Tentativas repetidas contam para o rate limit e podem acionar o Loop Detector. O solicitante fica `WAITING(agent_reply|approval)` na Execution enquanto aguarda decisão.

---

## 27. File Ownership

### 27.0 Isolation Policy — escolher isolamento suficiente

Isolamento tem custo (disco, I/O, merge, complexidade). Por padrão o Cortex escolhe o **menor isolamento que garante segurança do trabalho**, não o máximo. A **Isolation Policy** é uma regra determinística, avaliada pelo Scheduler na admissão da Execution, a partir de atributos da Task (`mutates_files`, `file_scope`, `risk`, presença de irmãs paralelas), de behaviors e do modo de autonomia.

| Estratégia | O que é | Quando usar |
| --- | --- | --- |
| `shared` | Workspace existente do projeto, sem locks formais | Task simples e **exclusiva** (nenhuma outra Execution ativa no projeto escreve) ou somente leitura/análise |
| `locks` | Workspace compartilhado com File Ownership (locks, reservations) | Tasks paralelas com `file_scope` **disjunto** e baixo risco de conflito |
| `worktree` | Git worktree + branch própria (seção 28) | Tasks paralelas com risco de conflito, `file_scope` desconhecido/amplo, tarefas longas ou de risco, spawns que editam código |
| `readonly` | Acesso somente leitura ao workspace/worktree de outra Task | **Review**, análise, geração de relatório |

Regras: (1) a escolha e o motivo são registrados na Execution (`workspace`) e na timeline; (2) a política pode **escalar** o isolamento quando um conflito é detectado (`locks → worktree`), nunca silenciosamente rebaixar; (3) `shared` e `locks` não dispensam permissões; (4) projetos sem Git só suportam `shared/locks/readonly`; (5) worktree **não** é obrigatória para toda Execution.

### 27.1 Problema

Dois agentes editando o mesmo arquivo (ou área) simultaneamente geram sobrescritas, conflitos de merge e testes inconsistentes. Ownership trata a **disputa lógica** por arquivos; worktrees (seção 28) tratam o **isolamento físico**. Os dois mecanismos se complementam.

### 27.2 Conceitos

| Conceito | Definição |
| --- | --- |
| **Ownership** | Registro de quem (agente/tarefa) é responsável por um caminho, conjunto de caminhos ou padrão |
| **Lock** | Direito exclusivo (escrita) ou compartilhado (leitura) por tempo determinado |
| **Reservation** | Intenção declarada de editar no futuro próximo (antes de começar), para planejamento e prevenção |
| **Conflict detection** | Detecção de interseção entre intenções/locks de agentes |
| **Release** | Liberação explícita (fim de tarefa) ou automática (timeout, morte do dono) |

### 27.3 Regras

1. **Leitura compartilhada, escrita exclusiva.** Vários leitores simultâneos; um escritor por vez.
2. **Detectar conflito antes de editar** quando possível (reservation na atribuição da task, com base em escopo de arquivos declarado ou inferido).
3. **Preferir isolamento por worktree** em tarefas paralelas complexas; locks são a camada fina para o mesmo worktree/área compartilhada.
4. **Locks têm owner, TTL e liberação garantida**: morte do dono (crash) libera locks via Recovery/Supervisor.
5. **Aquisição de múltiplos locks é atômica** (tudo ou nada) ou em ordem global, para evitar deadlock.
6. **Escopo declarado:** a task pode declarar `file_scope` (globs/diretórios). Escrita fora do escopo gera aviso/bloqueio conforme política.
7. **Locks não substituem permissões**: ter lock não autoriza `filesystem.write` sem permissão.

### 27.4 Dois agentes precisam do mesmo arquivo

Fluxo:

1. Agente B solicita escrita; Core detecta lock/ownership de A.
2. Política decide:
   - **Serializar:** B fica `WAITING` (`waiting_on: lock`) até A liberar; `file.lock_waiting` emitido; timeout de espera.
   - **Isolar:** B recebe worktree própria; conflito é resolvido no **merge** (com review).
   - **Reassinalar:** a task de B é bloqueada até A concluir (dependência inferida adicionada ao grafo).
   - **Escalar:** se não resolvível, `ask-human`.
3. Registrado com `file.conflict_detected` e decisão tomada.

### 27.5 Limitações

Detecção prévia é **best-effort** (nem todo runtime declara quais arquivos vai editar). Por isso a defesa em profundidade: reservation (planejamento) + worktree (isolamento físico) + detecção em `agent.file_changed` (observação) + review/merge (resolução final).

---

## 28. Git Worktrees

### 28.1 Objetivo

Permitir **trabalho paralelo real** com isolamento físico: cada agente/tarefa que precise editar código em paralelo recebe uma worktree (diretório + branch próprios) do mesmo repositório.

```text
project (repositório principal / workspace root)
 ├── .worktrees/agent-a   (branch cortex/agent-a-<task>)
 ├── .worktrees/agent-b   (branch cortex/agent-b-<task>)
 └── .worktrees/agent-c   (branch cortex/agent-c-<task>)
```

(O local e o padrão de nomes são decisões de implementação; o requisito é **organização previsível, fora do workspace principal quando possível, e registrada**.)

### 28.2 Quando criar

Somente quando a **Isolation Policy** (seção 27.0) escolhe `worktree` para a Task: tarefas paralelas com risco de conflito, `file_scope` amplo/desconhecido, longa duração, risco alto ou spawns que editam código. Tasks simples e exclusivas, análises e reviews não criam worktree (reviews usam acesso `readonly` à worktree do autor).

**Titularidade:** a worktree é um **lease da Task**, usado por uma Execution por vez. O registro guarda `worktree_id`, `task_id`, `execution_id` corrente (e histórico), `agent_id`, path, branch e `base_ref`. Em retry, a política decide **reaproveitar** (se a Execution anterior não deixou o estado suspeito) ou **recriar** a partir de `base_ref`, preservando a anterior até o merge/descarte confirmado.

### 28.3 Ciclo de vida

```text
CREATE   → Git Manager cria worktree + branch; registra { worktree_id, path, branch, agent_id, task_id, base_ref }
ASSOCIATE→ Execution usa worktree como workspace/diretório de trabalho do processo
WORK     → Agente edita; commits na branch do agente (política: commits automáticos ou apenas pelo agente)
REVIEW   → Task de review lê a worktree (somente leitura) / diff contra base
MERGE    → Integração controlada (fast-forward, merge ou squash conforme política) com testes; conflitos → resolução (agente integrador ou usuário)
CLEANUP  → Remove worktree e (opcional) branch após integração; nunca remove worktree em uso
RECOVER  → Detecta worktrees órfãs/abandonadas e decide (limpar com segurança, preservar, perguntar)
```

### 28.4 Regras

1. **Registrar** path, branch, agent_id, task_id, base_ref e estado de cada worktree (persistido).
2. **Nunca apagar worktree em uso** (processo vivo, lock ativo, merge pendente).
3. **Nunca descartar trabalho não integrado sem confirmação** (branch com commits não mesclados é preservada ou exportada antes de cleanup).
4. **Fluxo commit → review → merge** explícito; merge é uma operação sensível (permission) e geralmente serializada (uma integração por vez no branch alvo).
5. **Operações Git destrutivas** (`reset --hard`, `clean`, `push --force`) classificadas como críticas.
6. **Workspace principal não é contaminado** por trabalho de agentes paralelos.
7. **Windows:** caminhos longos, bloqueios de arquivo por processos abertos (antivírus/indexador), e remoção de diretórios em uso exigem tratamento específico (seção 47).
8. **Limite de worktrees ativas** (disco e I/O) integrado ao Resource Manager.

### 28.5 Merge e conflitos

- Integração em branch alvo segue **ordem determinada pelo grafo** (dependências) quando possível.
- Conflito de merge → task de resolução (`integration`) com ownership exclusivo sobre os arquivos em conflito, executada por agente integrador ou usuário.
- Testes pós-merge fazem parte da definição de concluído do nó de integração.

### 28.6 Recovery

- No boot, Recovery lista worktrees via Git e compara com registros: *registrada e existente* (reassociar), *registrada e ausente* (marcar perdida), *existente e não registrada em padrão Cortex* (órfã; tratar com cuidado, nunca apagar sem verificar que é do Cortex e sem trabalho não integrado).

---

## 29. Loop Detection

### 29.1 Problema

Agentes frequentemente entram em ciclos improdutivos:

```text
edit → test → fail → edit → test → fail → ...
```

Isso consome tokens, tempo, CPU e pode causar estragos. LLM não deve ser o detector; é um problema de **assinatura e contagem**.

### 29.2 Sinais e assinatura

O **Loop Detector** (determinístico) constrói uma **assinatura** por janela de execução a partir de:

| Sinal | Exemplo |
| --- | --- |
| Repetição de ações | Mesma sequência de `tool_called` |
| Mesmas mensagens | Saída/mensagens quase idênticas (hash normalizado) |
| Mesmos arquivos | Conjunto de `agent.file_changed` se repete |
| Mesmos testes | Mesmo teste falhando repetidamente |
| Mesmo erro | Mesma assinatura de erro (normalizada: sem timestamps, paths voláteis) |
| Tempo | Muito tempo sem progresso mensurável |
| Tentativas | Contagem de ciclos na janela |

`LoopSignature = hash(task_id, conjunto de arquivos, comandos/testes, assinatura de erro)`.

### 29.3 Detecção

1. Manter janela deslizante de assinaturas por execução.
2. Contabilizar repetições em janela definida.
3. **Suspeita** (`loop.suspected`) acima de limiar baixo; **confirmação** (`loop.confirmed`) acima de limiar alto.
4. **Distinguir repetição legítima de ciclo improdutivo** quando houver evidência de progresso: erro muda, número de testes passando aumenta, diff cresce de forma útil, arquivos novos tocados. Progresso mensurável **reinicia** o contador.
5. Limiares configuráveis por projeto/behavior.

### 29.4 Ações

| Ação | Quando |
| --- | --- |
| **Pause** | Ao confirmar loop: pausa (se suportado) ou `interrupt`; agente vai a `BLOCKED(loop)` |
| **Retry** | Nova tentativa com contexto limpo/diferente (worktree limpa, contexto resumido) |
| **Change agent** | Rerouting para outro runtime/modelo (respeitando fallbacks e limites) |
| **Ask human** | Pedir intervenção (padrão em Manual/Assisted) |
| **Abort** | Cancelar a tarefa e registrar causa (padrão após esgotar ações anteriores) |

Ação padrão é configurada por behavior e modo de autonomia; **sempre** há um teto: o sistema não alterna entre ações indefinidamente.

### 29.5 Observabilidade

Evento `loop.suspected/confirmed` contém: assinatura (resumida), contagem, janela, evidências de (não-)progresso e ação tomada. Aparece na timeline.

---

## 30. Persistence

### 30.1 Requisito arquitetural

O Cortex necessita de uma **camada de persistência local** com escrita atômica, versionamento de schema/migrações e política de retenção. A tecnologia **não é fixada aqui** (depende do repositório ou da Sessão 1/17, com motivo, benefício, trade-off e impacto registrados). O acesso é sempre por repositórios/portas (`StoragePort`).

### 30.2 Três categorias distintas

| Categoria | O que contém | Natureza | Fonte de verdade para |
| --- | --- | --- | --- |
| **Durable Domain State** | Projects, Agents (definição), Tasks, Task Graph, estado lógico atual (Agent/Task/Execution não terminal), Sessions (metadados), permissões, políticas, quotas, approvals pendentes, mensagens pendentes, registros de worktrees e locks, skills/hooks/behaviors | Estado **atual**, mutável | Operação e **Recovery** |
| **Execution History** | Executions terminadas (imutáveis), `RoutingDecision`, session bindings, resultados, causas de falha, uso de recursos, referências a logs | Registro **histórico** por Task/Execution, append-only após terminar | Retry, auditoria de decisão, custo, timeline de uma Task |
| **Event Journal** | Eventos relevantes append-only, com correlation/causation | Fatos cronológicos | Timeline, diagnóstico, projeções (não é a fonte de verdade do estado) |

Estado **volátil** (PID, handles, timers, buffers, métricas instantâneas) não é persistido, salvo os metadados mínimos de reconciliação (`pid + process_start_time`, `session_id`, `runtime_session_ref`).

### 30.3 O que é obrigatório em cada fase

| Fase | Domain State | Execution History | Event Journal |
| --- | --- | --- | --- |
| **V1.0** | Projects, Agents, configuração | — (não há Tasks) | — (logs estruturados apenas) |
| **V1.5** | + Tasks, mensagens, skills/hooks/behaviors, decisões de routing básicas; resultado e tentativa da Task em estrutura **com os mesmos campos** de Execution (migração mecânica para V2) | Mínimo: resultado/tentativas da Task | Opcional: não exigido |
| **V2** | Completo, com versão de schema, migrações, escrita atômica | Completo (Executions imutáveis, retry, custo) | Obrigatório, com retenção e replay para projeções |

**A arquitetura permite evoluir** para journal/replay sem exigir que a V1 seja construída como sistema distribuído nem como event sourcing: o Domain State é sempre suficiente para recovery.

### 30.4 O que precisa sobreviver a restart

Projects, Agents, Tasks e Task Graph, estado lógico (Agent/Task/Execution), Executions e histórico, Session metadata, Messages pendentes, Permissions/Policies/Autonomy/quotas, approvals pendentes, registros de worktrees e locks, configuração de skills/hooks/behaviors. **Não** persistir stdout completo, buffers de log ilimitados nem segredos.

### 30.5 Consistência

| Requisito | Descrição |
| --- | --- |
| **Escrita atômica** | Snapshots/registros críticos nunca ficam parciais (temp + rename atômico, ou transação) |
| **Transação lógica** | Operações compostas (ex.: criar Execution + reserva + vínculo) são tudo-ou-nada |
| **Intent × committed** | Operações cujo efeito é externo (criar processo/worktree) registram intenção antes e confirmação depois, para o Recovery distinguir tentativa de fato |
| **Idempotência** | Reaplicar recovery não duplica efeitos |
| **Versionamento** | Todo registro persistido tem versão de schema; migrações explícitas e testadas |
| **Retenção** | Política por idade/volume; falhas e auditoria crítica preservadas |
| **Corrupção** | Detectada; fallback ao último snapshot válido + diagnóstico acionável |

### 30.6 Snapshot + Journal (V2)

Snapshots periódicos do Domain State, mais Journal incremental. No boot: carregar snapshot, reconciliar com a realidade. O Journal enriquece auditoria e timeline, mas o Recovery **não depende** de replay para ser correto.

---

## 31. Crash Recovery

### 31.1 Princípios

1. **Idempotente:** executar duas vezes produz o mesmo resultado, sem duplicar Agents, Executions, processos, worktrees, mensagens.
2. **Reconciliar, não confiar:** o estado persistido é uma *hipótese*; a realidade (SO, Git, filesystem) é verificada antes de agir.
3. **Seguro por padrão:** na dúvida, marcar `CRASHED/BLOCKED` e pedir decisão; nunca reiniciar em massa nem repetir efeito potencialmente destrutivo.
4. **Observável:** cada decisão vira evento `recovery.*` e aparece na timeline da Task afetada.
5. Acontece **antes** de aceitar comandos de execução.
6. Reconcilia, camada a camada: **Project → Task → Execution → Agent → Runtime Session → Process → Worktree → Locks → Resources**.

### 31.2 Algoritmo no startup (conceitual)

```text
1. Carregar Domain State (+ snapshot); validar versão e integridade.
2. Construir o "mundo real": processos vivos com marker do Cortex (PID + start_time), worktrees via Git, locks/arquivos.
3. Process → Session → Agent:
     para cada Process/Session registrado como ativo: existe? start_time confere? marker confere?
       confirmado → decidir reattach (se adapter/runtime suporta) ou encerrar de forma controlada
       não confirmado → Process LOST→CRASHED/EXITED; Session LOST; Agent CRASHED (liberar)
4. Execution: toda Execution não terminal sem Session/Process confirmados → CRASHED(cortex_restart|process_lost).
5. Task: toda Task RUNNING/WAITING sem Execution viva → READY (retry seguro) ou BLOCKED (retry potencialmente destrutivo / sem política).
6. Resources: reconstruir accounting a partir de Executions confirmadas; liberar reservas órfãs.
7. Worktrees e Locks: reassociar, marcar perdidas ou tratar órfãs (31.4); liberar locks cujo dono não existe.
8. Processos órfãos (marker do Cortex sem Session/Execution válida): encerrar a árvore com segurança.
9. Approvals e mensagens pendentes: manter; expirar o vencido.
10. Emitir core.recovery_completed com resumo.
```

### 31.3 Matriz de reconciliação (divergências entre camadas)

| Task | Execution | Session | Process | Diagnóstico | Ação do Recovery |
| --- | --- | --- | --- | --- | --- |
| `RUNNING` | `RUNNING` | `ACTIVE` | **inexistente** | Process morreu | Process `CRASHED`; Session `LOST`; Execution `CRASHED`; Task `READY` (retry) ou `BLOCKED` |
| `RUNNING` | `RUNNING` | `ACTIVE` | existe, **não pertence** (PID reutilizado / start_time difere) | PID reutilizado | **Não tocar** no processo alheio; tratar como Process inexistente |
| `RUNNING` | `RUNNING` | `ACTIVE` | existe e confirmado | Sobreviveu ao restart | Reattach (se `resume/attach`) ou encerrar e `CRASHED(cortex_restart)` |
| `RUNNING` | **inexistente** | — | — | Task sem tentativa viva | Task `READY` (nova Execution) |
| `READY/QUEUED` | `QUEUED/ADMITTED` | — | inexistente | Reserva sem processo | Execution `CANCELLED`; liberar reserva; Task `READY` |
| qualquer | **inexistente / terminal** | `ACTIVE` | existe | Session/Process órfãos de Execution terminada | Encerrar Session e Process; registrar |
| — | — | — | existe com marker | **Process órfão** (sem Execution nem Session válida) | Encerrar a árvore após validar identidade; `process.orphan_detected` |
| qualquer | `COMPLETED` | `ACTIVE` | existe | Execution terminou, recursos não liberados | Fechar Session; liberar reserva; Agent `READY` |
| `COMPLETED` | `COMPLETED` | `CLOSED` | existe | Process esquecido | Encerrar (órfão) |
| qualquer | qualquer | — | — | Agent `BUSY` sem `current_execution_id` | Agent `READY` (ou `CRASHED` se Session inexistente) |
| `RUNNING` | `RUNNING` | `ACTIVE` | existe | mas **worktree ausente** | Execution `CRASHED(workspace_lost)`; Task `BLOCKED` para decisão |
| qualquer | `RUNNING` | `ACTIVE` | existe | **Lock** sem dono vivo | Liberar lock; se o dono existe, manter |

Regra de ouro: *a realidade vence o registro; o Recovery só destrói o que consegue provar que pertence ao Cortex.*

### 31.4 Cenários

| Cenário | Efeito | Tratamento |
| --- | --- | --- |
| **Cortex fecha inesperadamente** | Processos filhos podem sobreviver; estados persistidos "ativos" | Prevenção: processos presos ao pai quando possível (seção 47.1) + marker. Recovery 31.2; sobreviventes confirmados: reattach ou encerrar |
| **Agent morre (Process/Session)** | Fato `process.crashed` | Execution `CRASHED`; Agent `CRASHED`; Supervisor classifica; Orchestrator decide retry/fallback; locks e reservas liberados; worktree preservada |
| **CLI trava** | Processo vivo sem progresso | Supervisor: `interrupt → cancel → kill`; Execution `FAILED(stalled)`; incidente |
| **Windows encerra processo (OOM/logoff)** | Morte inesperada, às vezes em massa | Igual a crash; se vários ao mesmo tempo: `resource.pressure` e **reduzir concorrência** antes de reiniciar |
| **Máquina reinicia** | Nenhum processo; PIDs inválidos | Todas as Executions ativas viram `CRASHED(cortex_restart)`; reinício **escalonado** ou aguardando o usuário (sem tempestade de processos) |
| **Processo órfão permanece** | Consome recursos | Validação de identidade (PID + start_time + marker) e término da árvore; nunca matar por nome |
| **Worktree abandonada** | Diretório sem Task/Execution ativa | Se há trabalho não integrado, **preservar e notificar**; se limpa e integrada, limpar; em dúvida, perguntar; nunca remover em uso |

### 31.5 Crash loops

Reinícios automáticos de Agent e retries de Task são limitados por janela (`N crashes em T`). Excedido: Agent `BLOCKED` (ou Task `BLOCKED`), incidente e sugestão de diagnóstico. Evita tempestade de restarts.

---

## 32. Integration Diagnostics

### 32.1 Objetivo

O Cortex deve **diagnosticar** o ambiente e as integrações de forma **acionável**: não apenas "Erro.", mas **o que falhou, onde, por quê, impacto e possível solução**.

### 32.2 O que verificar

| Verificação | Detalhes |
| --- | --- |
| **Claude Code / Codex / OpenCode / Gemini CLI** | Executável encontrado? Versão suportada? Autenticado? Consegue iniciar? |
| **Git** | Instalado? Versão? Repo válido? Suporte a worktree? Identidade (user.name/email)? |
| **Node** | Presente/versão (se o runtime/CLI exigir) |
| **Python** | Presente/versão (se exigido por alguma integração) |
| **PATH** | Resolução de executáveis; PATH do processo do Cortex ≠ PATH do terminal do usuário (comum no Windows para apps desktop) |
| **Executáveis** | Extensões (`.exe`, `.cmd`, `.ps1`), shims, wrappers |
| **Versões** | Compatibilidade com adapter (contrato testado) |
| **Permissões** | Escrita em diretórios do Cortex, workspace, worktrees; execução de binários |
| **Configurações** | Config do Cortex válida; chaves/variáveis necessárias presentes (sem exibir valores) |
| **Rede/auth** (quando relevante) | Falhas de autenticação do runtime, expiração |
| **Disco/recursos** | Espaço, limites |

### 32.3 Formato de diagnóstico

```text
DiagnosticResult {
  check_id, component, status: ok | warning | blocking | unknown
  what:        "Executável 'codex' não encontrado"
  where:       "PATH do processo do Cortex"
  why:         "O diretório de instalação não está no PATH visível ao app"
  impact:      "Agentes com runtime Codex não podem iniciar; demais runtimes não são afetados"
  remediation: [ "Adicionar <dir> ao PATH ou configurar caminho explícito em Settings → Runtimes", "Reiniciar o Cortex" ]
  evidence:    { versão detectada, caminho tentado, código de erro }
  severity
}
```

- **Warning ≠ blocking:** diferenciar o que impede o uso do que apenas degrada.
- Evidências **sem segredos**.
- Mensagens em linguagem acionável, com comando/ação sugerida quando possível.

### 32.4 Onde aparece

- `cortex doctor` (CLI), tela de Settings/Diagnostics (UI), tool MCP de diagnóstico, e **automaticamente** quando um start falha (o erro do agente referencia o diagnóstico relevante).
- Resultados são cacheados com TTL curto e reexecutáveis; não devem bloquear a UI (execução assíncrona e cancelável).

---

## 33. Observability

### 33.1 Pilares

| Pilar | O que é | Observações |
| --- | --- | --- |
| **Logs** | Registros estruturados por módulo, nível e correlation_id | Rotação e limites; **redaction** de segredos; sem despejar buffers gigantes |
| **Metrics** | Séries de CPU/RAM (quando disponíveis), contagem de processos, duração de tasks, retries, falhas, spawns, espera por recursos | Ausente ≠ zero; custo financeiro só com telemetria confiável |
| **Events** | Fatos do sistema (Event Bus) | Base da timeline |
| **Traces** | Cadeia causal por correlation/causation | Reconstrói "o que causou o quê" |
| **Timeline** | Visão cronológica filtrável | Seção 34 |
| **Resource usage** | Consumo total e por agente | Seção 35 |
| **Routing decisions** | Candidatos, exclusões, motivo | Auditável |
| **Permission decisions** | Quem pediu, decisão, regra | Audit log |
| **Spawning** | Pedidos, aprovações, negações, árvore parent/child | Visível |
| **Failures/incidents** | Causa preservada, classificação, ação tomada | Detalhe abrível na UI |

### 33.2 Princípios

1. **Logs com contexto, sem ruído:** nível, módulo, correlation_id; nada de `console.log` solto.
2. **Sem segredos:** tokens, chaves, cookies passam por redaction antes de qualquer sink.
3. **Retenção e tamanho limitados:** logs rotacionados; stdout de agentes em ring buffer + arquivo truncado; nunca crescimento infinito.
4. **Baixo overhead:** coleta de métricas em intervalos moderados; amostragem; coalescência de eventos.
5. **Falha de coleta = desconhecido**, não zero.
6. **Investigável:** dado um agente/task/erro, é possível chegar à sequência de eventos relacionada em poucos cliques.
7. **Separação entre log técnico e evento de domínio:** logs são para engenheiros; eventos são para o sistema e para a UI.

### 33.3 Incidentes

O Supervisor/Recovery abrem **incidentes** (`incident.opened`) para falhas relevantes (crash loop, stalled, órfãos, pressão de recursos, falha de integração), com severidade, componentes afetados e resolução (`incident.resolved`). A UI os agrega ("o que precisa da minha atenção").

---

## 34. Execution Timeline

### 34.1 Definição

A **Timeline** é a reconstrução cronológica, filtrável e correlacionada do que aconteceu. Ela é **centrada na Task** (e não apenas no Agent): deve responder *"o que aconteceu com esta Task?"*, atravessando Executions, Agents, Sessions e Processes.

```text
Task Created
 ↓
Plan validated / Task READY
 ↓
Execution #1 Created            (attempt 1)
 ↓
Routing decision                (runtime/modelo/agente, candidatos e exclusões)
 ↓
Execution Admitted              (reserva de recursos; isolamento escolhido)
 ↓
Agent Selected / Session Opened
 ↓
Runtime Selected → Process Started
 ↓
Tool Called · File Changed · Message Sent · Permission requested/decided
 ↓
Execution #1 Failed (cause=timeout)        ← Supervisor
 ↓
Retry Created (Task READY, attempt 2, fallback Router)
 ↓
Execution #2 Created → Admitted → Started   (outro Agent / outro runtime)
 ↓
Review (Task de review) → Approval
 ↓
Execution #2 Completed
 ↓
Task Completed  (→ Merge, se aplicável)
```

### 34.2 Eixos de visão

| Visão | Pergunta | Chave |
| --- | --- | --- |
| **Por Task** (principal) | O que aconteceu com esta Task, em ordem? | `task_id` |
| **Por Execution** | Detalhe de uma tentativa: recursos, processo, logs, ferramentas | `execution_id` |
| **Por Agent** | O que este executor fez ao longo da vida? | `agent_id` |
| **Por projeto / objetivo** | O objetivo avançou? Quem bloqueia? | `project_id`, `correlation_id` raiz |
| **Por Process** | Ciclo de vida do processo e sua posse | `process_id` |

### 34.3 Correlation e reconstrução

- A operação raiz (objetivo, comando) cria `correlation_id`; eventos e mensagens o propagam e registram `causation_id`.
- `execution_id` aparece em todo evento de atividade, permitindo agrupar tentativas dentro da Task.
- É possível reconstruir uma execução: contexto fornecido, `RoutingDecision`, reserva, isolamento, mensagens, arquivos alterados, permissões, falhas e retries.
- **V1.5:** timeline simples a partir de eventos em memória e logs estruturados. **V2:** projeção sobre o Event Journal, com filtros e agrupamento.

### 34.4 Funcionalidades esperadas

Filtro por Task/Execution/Agent/tipo/severidade; agrupamento de eventos repetitivos **sem ocultar falhas**; abrir o detalhe de uma falha com causa e contexto; exibir decisões (routing, permissions, spawning, isolation) com motivos; atualização visual moderada; histórico preservado conforme retenção.

---

## 35. Resource Dashboard

### 35.1 Objetivo

Responder rapidamente: **"O que está consumindo minha máquina e por quê? Posso adicionar mais trabalho?"**

### 35.2 Conteúdo

```text
┌ Máquina ──────────────────────────────────────────────┐
│ CPU total  █████░░░░░  48%      RAM total  ██████░░░ 62% │
│ Disk I/O   leve                 Processos do Cortex: 5/6 │
├ Limites ───────────────────────────────────────────────┤
│ agentes executando 3/4  │ tasks paralelas 2/3 │ fila: 2  │
├ Por agente ────────────────────────────────────────────┤
│ agent-backend   BUSY      CPU 22%  RAM 640 MB  proc 2    │
│ agent-frontend  BUSY      CPU 15%  RAM 410 MB  proc 1    │
│ agent-review    READY     CPU  0%  RAM  95 MB  proc 1    │
│ agent-db        (sem processo)  —  —                      │
├ Fila de espera ────────────────────────────────────────┤
│ task-17  aguardando vaga de processo (prioridade normal) │
└────────────────────────────────────────────────────────┘
```

(Ilustração conceitual; não é especificação visual.)

### 35.3 Regras

| Regra | Detalhe |
| --- | --- |
| **CPU/RAM total** | Da máquina e do conjunto de processos do Cortex (distinguir) |
| **CPU/RAM por agente** | Soma dos processos da árvore do agente, quando mensurável |
| **Processos** | Contagem real, com limite configurado |
| **Estado** | Estado real do agente (não inventado) |
| **Diferenciar processo ativo de agente cadastrado** | Agentes sem processo aparecem como "sem processo", não com consumo zero |
| **Fila** | Mostrar o que espera e **por quê** (limite atingido, dependência, aprovação) |
| **Limites** | Exibir limites configurados e percentual de uso |
| **Falha de coleta** | Exibir **"indisponível"**, nunca `0` |
| **Atualização** | Intervalos moderados; throttling de renderização |

### 35.4 Ações a partir do dashboard

Ajustar limites, pausar admissão, parar agente de maior consumo, abrir agente/tarefa relacionados. Todas as ações passam pela Cortex API (e Permission System quando aplicável).

---

## 36. Desktop UI

### 36.1 Papel

A UI é uma **janela para o estado real do Core**. Não implementa regras de negócio, não gerencia processos e não inventa estados.

### 36.2 Estrutura conceitual

```text
┌──────────────┬───────────────────────────────────────────────┐
│ Sidebar      │ Área principal                                  │
│              │                                                 │
│ Projetos     │ (Project View | Agent View | Task View |        │
│  └ Agentes   │  Timeline | Resources | Settings)               │
│ Tarefas      │                                                 │
│ Recursos     │                                                 │
│ Timeline     │                                                 │
│ Settings     │                                                 │
└──────────────┴───────────────────────────────────────────────┘
```

| Elemento | Função |
| --- | --- |
| **Sidebar** | Navegação: projetos, agentes (com indicador de estado real), tarefas, recursos, timeline, settings |
| **Projetos** | Seleção/criação de projeto; resumo de saúde |
| **Agentes** | Lista com nome, runtime, estado e identificador curto; botão de criar |
| **Tarefas** | Lista e grafo; filtros por estado |
| **Agent View** | Detalhe de um agente (seção 37) |
| **Terminal** | Visão da sessão do agente (entrada/saída) quando `interactive_input`/`streaming` disponíveis |
| **Logs** | Logs estruturados e saída do processo, com limites e busca |
| **Timeline** | Eventos correlacionados (seção 34) |
| **Recursos** | Dashboard (seção 35) |
| **Settings** | Limites, autonomy, runtimes, diagnostics, permissões, skills, hooks, behaviors |

### 36.3 Princípios de UX

1. **O usuário entende rapidamente:** o que está rodando, o que está esperando, o que falhou, o que precisa de decisão dele.
2. **Estados reais:** botão desabilitado quando a ação é inválida no estado real; loading enquanto a operação não terminou; animação não mascara trabalho pendente.
3. **Erros compreensíveis:** mensagem operacional + remediação; stack trace só como detalhe expansível.
4. **IDs internos ocultos** quando não ajudam; ID curto visível quando ajuda a correlacionar.
5. **Sem métricas simuladas:** se não existe no Core, não aparece na UI (a V1.0 não simula métricas avançadas).
6. **Atualização moderada:** agrupar eventos, evitar repaint frenético, virtualizar listas grandes.
7. **Atenção primeiro:** aprovações pendentes, incidentes e bloqueios têm destaque.
8. **Consistência com CLI/MCP:** qualquer coisa que a UI faz também é possível pelos mesmos casos de uso.

### 36.4 Evolução por versão

| Versão | UI |
| --- | --- |
| V1.0 | Tela simples: lista de agentes, criar agente, detalhes básicos, saída do runtime, controles start/stop/restart |
| V1.5 | Mensagens, skills, hooks/behaviors, routing visível, tarefas básicas |
| V2 | Task graph, resource dashboard, timeline, aprovações, spawning tree, diagnostics |

---

## 37. Agent View

### 37.1 Conteúdo

| Área | Informação |
| --- | --- |
| **Identidade** | Nome, ID curto, projeto, parent (se spawnado), profundidade |
| **Runtime** | Runtime, versão do CLI, modelo, saúde |
| **Estado** | Estado real da state machine, desde quando, motivo da última transição |
| **Trabalho** | Task e Execution atuais, dependências, Execution N/Max, tempo decorrido/limite |
| **Progresso** | Marcos/eventos relevantes (sem inventar percentuais não mensuráveis) |
| **Recursos** | CPU/RAM/processos do agente (ou "indisponível"); processo ativo ou não |
| **Logs** | Saída do runtime (stdout/stderr separados), logs do Cortex para o agente |
| **Terminal** | Entrada interativa quando suportada |
| **Mensagens** | Inbox/outbox, últimas mensagens relevantes, pedidos pendentes |
| **Capabilities** | Declaradas vs confirmadas |
| **Permissions** | Efetivas, pendentes de aprovação, histórico recente |
| **Worktree/ownership** | Worktree, branch, arquivos sob lock, mudanças recentes |
| **Contexto** | Referências ao contexto fornecido (proveniência) |

### 37.2 Ações

| Ação | Habilitada quando |
| --- | --- |
| Start | Agent `CREATED`, `STOPPED`, `FAILED`, `CRASHED` |
| Stop (Agent) / Cancel (Execution ou Task) | Agent `STARTING/READY/BUSY`; Execution não terminal |
| Restart | Agent com Process, ou `CRASHED/FAILED` |
| Enviar entrada | `interactive_input` confirmada e estado que aceita |
| Pause / Resume | Capability confirmada |
| Interromper | Capability `interrupt` e Agent `BUSY` |
| Reatribuir Task (cria nova Execution) | Task `READY/BLOCKED`, ou Execution cancelável |
| Aprovar/negar pedido | Há pedido pendente |
| Abrir worktree/diff | Worktree existe |
| Remover | Sem processo ativo (ou após stop) |

Cada ação é uma chamada à Cortex API; a UI nunca "tenta" uma ação inválida para ver se funciona.

---

## 38. Project View

### 38.1 Conteúdo

| Área | Informação |
| --- | --- |
| **Projeto** | Nome, workspace root, repositório/branch base, modo de autonomia, políticas aplicadas |
| **Task Graph** | Visualização do DAG com estados, dependências, caminho crítico, bloqueios |
| **Agentes** | Quem está no projeto, estado, tarefa atual, relação parent/child |
| **Progresso** | Fração de tasks concluídas, tempo, tentativas, retries |
| **Recursos** | Uso do projeto no total (processos, CPU/RAM, worktrees) |
| **Eventos** | Timeline filtrada do projeto |
| **Problemas** | Incidentes abertos, tarefas bloqueadas e motivos, aprovações pendentes, loops suspeitos |

### 38.2 Objetivo

Dar ao usuário a resposta a: "Estou próximo de terminar? O que está travando? O que precisa de mim?"

---

## 39. CLI

### 39.1 Papel

A CLI do Cortex é uma **superfície alternativa de controle** para automação, scripts, diagnóstico e uso sem UI. Ela **opera sobre os mesmos serviços do Core** e **não duplica lógica de negócio**.

> Não confundir: "CLI do Cortex" (comando `cortex`) ≠ "CLIs dos runtimes" (Claude Code, Codex...).

### 39.2 Comandos conceituais

```text
cortex project list | create | select
cortex agent   list | create | start | stop | restart | show
cortex task    list | create | run | status | cancel
cortex runtime list                      # adapters disponíveis, saúde, capabilities
cortex status                            # saúde resumida: agentes, recursos, incidentes
cortex doctor                            # diagnóstico do ambiente
```

(O conjunto exato e a sintaxe são definidos na Sessão 13, respeitando os comandos mínimos do TODO.)

### 39.3 Contrato da CLI

| Aspecto | Regra |
| --- | --- |
| **Saída humana** | Legível, concisa |
| **Saída JSON** | Opção para automação (`--json` ou equivalente) onde for útil |
| **Códigos de saída** | Consistentes e documentados (sucesso, erro de uso, erro de integração, falha interna, ação requerida) |
| **stderr/stdout** | Erros e diagnóstico em stderr; dados em stdout |
| **Sem lógica duplicada** | Cada comando é fina camada sobre um caso de uso do Application Layer |
| **Permission System** | A CLI **não** contorna permissões |
| **Idempotência** | Comandos como `start`/`stop` seguem a semântica do Core |
| **Sem segredos na saída** | Redaction igual ao restante |

### 39.4 CLI e processo do Cortex

Decisão arquitetural a ser tomada com base no código real: a CLI pode (a) conversar com a instância do Cortex em execução por um canal local, ou (b) usar a mesma biblioteca do Core para operar o armazenamento diretamente quando o Cortex não está rodando. **Seja qual for a escolha, não pode haver duas fontes de verdade conflitantes nem dois "donos" simultâneos dos mesmos processos.** Esta restrição deve guiar a Sessão 13.

---

## 40. MCP

### 40.1 Papel

O **Cortex MCP Server** permite que **agentes externos** (por exemplo, Claude Code) interajam com o Cortex como com uma ferramenta: consultar agentes, criar agentes, enviar comandos, interromper, consultar tarefas e, nas fases seguintes, pedir spawn/delegação/permissão.

```text
Claude Code (ou outro agente com suporte MCP)
      ↓  (tool call)
Cortex MCP Server       ← valida schema, autentica, aplica Permission System
      ↓
Cortex API / Core       ← mesmos casos de uso da UI e CLI
      ↓
Agent / Task / Project
```

### 40.2 Princípios

1. **MCP é uma superfície, não um Core paralelo:** tools são compostas de **comandos e consultas do Core**.
2. **Ferramentas pequenas e estáveis**, com **schemas explícitos** para argumentos e resultados; resultados legíveis e IDs dos recursos criados.
3. **Autorização:** nenhum tool administrativo sem passar por permissões. MCP **não pode** contornar o Permission System.
4. **Identidade do chamador:** o Core precisa saber *quem* está chamando (agente X da sessão Y) para aplicar escopo, quotas e rate limit. Chamadas sem identidade confiável têm escopo mínimo.
5. **Event bridge:** o MCP pode expor consulta/stream de eventos relevantes (com filtro e limites).
6. **Não quebrar o startup:** falha do servidor MCP não impede o Cortex de iniciar (isolamento de falha); aparece como diagnóstico.
7. **Segurança contra injeção:** argumentos vindos de agentes são tratados como entrada não confiável (validação, tamanhos máximos, sem execução de strings como comandos).

### 40.3 Ferramentas potenciais

| Fase | Ferramentas |
| --- | --- |
| **V1.5 inicial (Sessão 6)** | `agents.list`, `agents.create`, `agents.get_state`, `agents.send` (comando/mensagem suportada), `agents.interrupt`, `tasks.list` (quando existir) |
| **V1.5 (Sessões 8–9)** | `tasks.create`, `tasks.status`, `messages.send`, `messages.inbox` |
| **V2** | `spawn.request`, `permissions.request`, `context.request`, `tasks.delegate`, `review.request`, `resources.snapshot`, `timeline.query`, `doctor.run` |

(Nomes ilustrativos; as Sessões definem o contrato final.)

### 40.4 Direção "Cortex como cliente MCP"

Além de servidor, runtimes com capability `mcp` podem receber o Cortex MCP como servidor configurado, de modo que os agentes gerenciados consigam falar com o Cortex. Essa configuração é feita pelo adapter, com credenciais/escopo por sessão, nunca com credenciais globais amplas.

---

## 41. Skills

### 41.1 Definição

**Skill** é um recurso **versionado** de instruções/conhecimento reutilizável (nome, origem, descrição, escopo, conteúdo referenciável) que pode ser entregue a agentes para orientar como executar certos tipos de trabalho.

### 41.2 Tipos e escopos

| Tipo | Escopo | Exemplo |
| --- | --- | --- |
| **Skill global** | Todo o Cortex | Convenções gerais de commit, estilo de resposta, regras de segurança |
| **Skill de projeto** | Um projeto | Arquitetura do repositório, comandos de teste, padrões de código |
| **Skill de agente** | Um agente | Especialização do agente (revisor de segurança) |
| **Skill de runtime** | Um runtime | Adaptações para peculiaridades de uma CLI |

### 41.3 Precedência e conflito

- Precedência: **global → projeto → agente** (o mais específico refina; nunca sobrescreve **silenciosamente** um escopo inferior).
- **Detectar conflito** de nome e origem; apresentar ao usuário; não resolver por "último que carregou".
- Skills podem ser **habilitadas/desabilitadas** sem apagar a definição.

### 41.4 Registry e validação

- **Manifesto** validado antes de habilitar (nome, versão, escopo, origem, conteúdo/referência, compatibilidade).
- **Versionamento:** versão semântica ou equivalente; atualização explícita; possibilidade de fixar versão por projeto.
- **Distribuição:** skills locais do projeto (no repositório ou no diretório do Cortex), globais (diretório global), e futuramente fontes remotas/marketplace (possibilidade futura, seção 66) com verificação de origem.
- **Aplicação:** informar ao runtime **apenas skills ativas**; usar **referência** em vez de duplicar conteúdo em cada agente quando o adapter permitir.

### 41.5 Segurança

Skills são conteúdo que influencia agentes: tratar origem como parte da confiança. Skills de fonte externa exigem aprovação explícita. Skills **não** podem conceder permissões (apenas orientar).

---

## 42. Hooks

### 42.1 Definição

**Hooks** são extensões **determinísticas** ligadas ao lifecycle: quando ocorre um evento (trigger), uma ação configurada é executada. A lógica crítica **não** vive em prompts.

### 42.2 Escopos

| Escopo | Uso |
| --- | --- |
| **Global** | Comportamentos para todo o Cortex (ex.: notificar quando qualquer agente falhar) |
| **Projeto** | Ex.: rodar lint antes de marcar task como concluída |
| **Agente** | Ex.: ao iniciar um agente específico, preparar ambiente |

### 42.3 Triggers (eventos disparadores)

`agent.created`, `agent.started`, `agent.failed`, `agent.crashed`, `task.started`, `task.completed`, `task.failed`, `worktree.created`, `permission.requested` etc. — sempre eventos do catálogo (seção 18).

### 42.4 Estrutura de um hook

```text
Hook {
  name, scope, enabled
  trigger         // tipo de evento
  filter          // condições sobre o payload (ex.: agent.runtime == X)
  order           // posição de execução entre hooks do mesmo trigger
  action          // ação tipada: executar comando permitido, emitir notificação, criar tarefa, enviar mensagem, etc.
  timeout, on_error: ignore | warn | block?  
}
```

### 42.5 Regras

1. **Execução previsível:** ordem determinística; hooks do mesmo trigger executam em ordem definida.
2. **Sem recursão não intencional:** um hook que gera evento que dispara o mesmo hook é detectado (profundidade/marca de origem) e interrompido.
3. **Duração e resultado registrados** (`hook.executed`/`hook.failed`).
4. **Isolamento:** falha de hook não derruba o fluxo principal (exceto hooks explicitamente marcados como *blocking gate* com política clara, ex.: pré-merge).
5. **Segurança:** hooks passam pelo **Permission System**; **não elevam privilégio** por conta própria; ações de execução de comando usam a mesma classificação de risco.
6. **Timeouts** obrigatórios.
7. **Não criar processos extras gratuitamente:** ações simples devem ser feitas no próprio processo.

---

## 43. Behaviors

### 43.1 Definição

**Behaviors** são **políticas configuráveis de comportamento** (não código arbitrário embutido na UI) que orientam decisões do Core em pontos bem definidos.

### 43.2 Exemplos

| Behavior | Efeito |
| --- | --- |
| **Review** | Toda task `implementation` exige review por agente distinto antes de `COMPLETED`; critérios; número de revisores |
| **Retry** | `max_retries`, backoff, quais classes de erro permitem retry, estratégia (mesmo agente/outro agente/worktree limpa) |
| **Routing** | Preferências padrão (ex.: tarefas de teste → runtime X), modo padrão (manual/policy/auto) |
| **Comunicação** | Limites de mensagens, quem pode falar com quem, política de discordância |
| **Autonomia** | Modo padrão, quando pedir aprovação, quotas padrão |
| **Isolamento** | Quando exigir worktree; política de merge |
| **Loop** | Limiares e ação padrão |
| **Ociosidade** | Tempo até liberar o Process de um Agent `READY` ocioso |

### 43.3 Regras

1. Ativar/desativar **por projeto e por agente**.
2. **Precedência de regras conflitantes** definida (mais restritivo vence para segurança; mais específico vence para preferências).
3. **Behaviors não contornam permissões críticas** (force push, deploy, delete nunca implicitamente liberados).
4. Behaviors são **dados** validados por schema, versionados e auditáveis; mudanças geram evento e ficam no audit.
5. Behaviors interagem com Policy Engine: policy decide permitido/negado/preferido; behavior parametriza o comportamento padrão.

---

## 44. Security Model

### 44.1 Modelo de ameaças

Premissa: **agentes e conteúdo que eles leem podem ser comprometidos, enganados ou simplesmente errar.** O usuário confia no Cortex para limitar o raio de impacto.

| Ameaça | Cenário | Mitigação |
| --- | --- | --- |
| **Comando perigoso** | Agente executa `rm -rf`, formatação, alteração de sistema | Classificação de risco de comandos, `terminal.execute` sob policy, restrição de diretório de trabalho, confirmação para alto risco, adapter configurando permissões mínimas do CLI |
| **Delete acidental** | Agente apaga arquivos importantes | `filesystem.delete` restrito/escopado, worktree isolada, backup via Git, aprovação |
| **Git force push** | Sobrescreve histórico remoto | `git.force_push` crítico, nunca implícito, confirmação explícita; push geralmente restrito a branches do agente |
| **Deploy indevido** | Publicação em produção | `deploy` crítico, confirmação sempre; sem credenciais de deploy no ambiente do agente por padrão |
| **Criação infinita de agentes** | Fork bomb lógico | Quotas, profundidade, spawn via Cortex, admission control (seções 25–26) |
| **Acesso indevido a outro projeto** | Agente lê/escreve fora do projeto | Escopo de projeto, diretório de trabalho restrito, permissão `context.read_cross_project` negada por padrão |
| **Runtime comprometido/atualização maliciosa** | CLI com comportamento inesperado | Detecção de mudança de versão, health, adapter trata saída como dado, privilégios mínimos, isolamento por processo |
| **Prompt injection** | Conteúdo de arquivo/web instrui o agente a burlar regras | O enforcement está no Core (não no prompt); contexto marca origem não confiável; ações sensíveis exigem permissão independente do que o agente "decidiu" |
| **Vazamento de segredos** | Tokens em logs/mensagens | Redaction, sem segredos em snapshots/journal, variáveis de ambiente filtradas ao criar processos |
| **Escalada via hooks/behaviors/skills** | Configuração concede mais poder | Hooks/behaviors/skills não elevam privilégio; mudanças auditadas |
| **MCP/CLI bypass** | Contornar o Permission System por outra porta | Enforcement único no Core/Application Layer |
| **Mensagens maliciosas entre agentes** | Agente tenta induzir outro | Mensagens são dados; sem herança de permissão; limites e auditoria |
| **Negação de serviço local** | Agente consome toda a máquina | Resource Manager, timeouts, limites de logs/buffers, throttling |

### 44.2 Princípios

1. **Menor privilégio por padrão.** Agentes começam com o mínimo; permissões são concedidas, não presumidas.
2. **Defesa em profundidade.** Capabilities + permissions + policy + isolamento (worktree) + quotas + auditoria.
3. **Enforcement no Core.** A UI pode esconder; o Core impede.
4. **Fail closed.** Dúvida na decisão de permissão → negar/pedir aprovação.
5. **Ações irreversíveis exigem confirmação humana** por padrão.
6. **Auditoria completa** de decisões sensíveis.
7. **Segredos nunca em claro** em logs, mensagens, snapshots, commits. Variáveis de ambiente de processos filhos são **lista permitida** (allow-list) ou filtradas.
8. **Entrada não confiável** (saída de agente, conteúdo de arquivo, argumentos MCP) nunca é executada como comando sem passar por validação e permissão.

### 44.3 Limitações honestas

O Cortex não é um sandbox de SO completo (a menos que a infraestrutura futura o forneça). Ele reduz risco por política, isolamento de worktree e controle de processos; um runtime que ignore as restrições do adapter continua sendo um risco. Isso deve ser comunicado ao usuário em documentação e em diagnósticos (por exemplo, quando um runtime não permite restringir certas ações).

---

## 45. Failure Model

### 45.1 Classificação

| Categoria | Definição | Resposta padrão |
| --- | --- | --- |
| **Recoverable** | O sistema pode restaurar estado coerente automaticamente, sem repetir o trabalho | Recovery/reconciliação; evento informativo |
| **Retryable** | Repetir a operação tem boa chance de sucesso e é seguro | Retry limitado com backoff; contagem; classificação |
| **Fatal** | Não há como prosseguir com aquela execução/tarefa | Estado terminal (`FAILED`/`CANCELLED`), causa preservada, dependentes bloqueados |
| **User-action-required** | Depende de decisão ou correção do usuário | `BLOCKED`/`WAITING` com explicação e remediação clara |

### 45.2 Falhas e classificação típica

| Falha | Classe | Comportamento |
| --- | --- | --- |
| Processo morreu inesperadamente | Retryable / Recoverable | `CRASHED`, restart limitado, crash loop → user-action |
| Timeout de execução | Retryable | Cancelar, retry com limite; se persistir → fatal |
| CLI travado (stalled) | Retryable | Interrupt → kill → retry |
| Executável não encontrado | User-action-required | Diagnóstico, remediação |
| Autenticação do runtime expirada | User-action-required | Mensagem clara; pausa a fila daquele runtime |
| Rate limit do provedor | Retryable (com backoff longo) | Backoff, rerouting/fallback opcional |
| Recursos insuficientes | Recoverable | Fila/espera; sem falha |
| Permissão negada | User-action-required | `BLOCKED` ou `FAILED(permission)` com explicação |
| Capability ausente | Fatal para aquele candidato | Fallback; se nenhum → user-action |
| Conflito de arquivo | Recoverable | Serializar/isolar/escalar |
| Conflito de merge | User-action-required (ou task de resolução) | Task de integração |
| Teste falha repetidamente | Retryable → loop | Loop detection → ações |
| Loop confirmado | User-action-required | Pause + ask-human/abort |
| Corrupção de armazenamento | Fatal/user-action | Fallback ao último snapshot + diagnóstico |
| Schema inválido de config | User-action-required | Erro de startup acionável |
| Worktree corrompida/ausente | Recoverable ou user-action | Recreate/preservar/perguntar |
| Erro interno (bug) | Fatal para a operação | Log completo, estado conhecido, sem derrubar o app |
| Falha de subscriber/hook | Recoverable | Isolado; registrado |
| Shutdown forçado do SO | Recoverable | Recovery no próximo boot |

### 45.3 Regras gerais

1. **Retry não é curativo para bug determinístico.** Retry só para falhas transitórias identificadas.
2. **Retry seguro versus destrutivo:** se a tentativa pode ter produzido efeitos externos (commits, deploys, alterações), retry exige isolamento (worktree limpa) ou confirmação.
3. **Sem retries infinitos:** contador + backoff + teto + detecção de loop.
4. **Preservar a causa original** em toda cadeia de erros.
5. **Erro estruturado**: `{ code, category, retryable, message, cause, remediation, correlation_id }`.
6. **Distinguir** falha do usuário, falha de integração e falha interna.
7. **Estado conhecido sempre:** após falha, o sistema registra o estado real (não deixa "STARTING" eterno).

---

## 46. Concurrency Model

### 46.1 Níveis de concorrência

| Nível | Descrição | Controlado por |
| --- | --- | --- |
| **Processos** | Quantos processos vivos | Resource Manager (`max_active_processes`) |
| **Agentes executando** | Quantos agentes ativos | Resource Manager / Autonomy |
| **Tasks paralelas** | Quantas tasks RUNNING | Scheduler (`max_parallel_tasks`) |
| **Sessões por runtime** | Limite por tipo de runtime | Resource Manager + Capability (`parallel_execution`) |
| **Arquivos** | Acesso concorrente a arquivos | File Ownership + Worktrees |
| **I/O interno** | Threads/tarefas assíncronas do próprio Cortex | Modelo de concorrência do Core |
| **Merge** | Integrações no branch alvo | Serializado |

### 46.2 Princípios para evitar race conditions

1. **Dono único do estado:** cada entidade mutável tem um único componente responsável por alterá-la (state machine do agente, state machine da task, registro do ProcessManager). Outros pedem via comando.
2. **Serialização por entidade:** operações sobre o mesmo agente/task são serializadas (fila por chave / ator por entidade), evitando interleaving (ex.: `start` e `stop` simultâneos).
3. **Comandos idempotentes** (start de ativo, stop de inativo): chamadas duplicadas por UI+CLI+MCP não corrompem estado.
4. **Reserva antes de agir:** admission control (recursos) e lock (arquivos) antes do efeito; liberação em todos os caminhos (`finally`).
5. **Check-then-act proibido sem atomicidade:** verificações e mutações que dependem uma da outra ocorrem sob a mesma serialização.
6. **Transações lógicas** para operações compostas (ex.: reserva + start + registro de processo).
7. **Eventos assíncronos não alteram estado diretamente:** um evento chega, vira um comando interno à entidade dona, processado de forma serializada.
8. **Cancelamento cooperativo** em operações longas (tokens de cancelamento), com liberação limpa.
9. **Timeouts em todo `await` externo** (processo, I/O, Git).
10. **Ordem global de aquisição de locks** (ou aquisição atômica de conjunto) para prevenir deadlock.
11. **Sem estado compartilhado mutável exposto:** consumidores recebem snapshots imutáveis.
12. **Reentrância controlada:** hooks e subscribers que geram novos comandos entram na fila, não executam recursivamente na mesma pilha.

### 46.3 Filas e ordenação

- Fila de execução do Scheduler: prioridade + aging, desempate determinístico.
- Fila de comandos por entidade: FIFO por entidade.
- Fila de mensagens por agente: prioridade + FIFO, TTL.
- Streams de eventos: ordem por stream preservada.

### 46.4 Casos clássicos

| Situação | Tratamento |
| --- | --- |
| Usuário clica "Start" duas vezes | A segunda chamada devolve o resultado da primeira (idempotência) |
| `stop` chega durante `STARTING` | Serializado: stop cancela start; resultado `CANCELLED` limpo, processo encerrado |
| Processo morre durante `stop` | `stop` concluído como sucesso; estado final coerente (não vira CRASHED por conta do stop solicitado) — distinguir término solicitado de não solicitado |
| Dois schedulers de fila (UI e MCP criam tasks simultaneamente) | Fila central única; criação serializada |
| Dois agentes querem o mesmo arquivo | Seção 27 |
| Reservas de recursos concorrentes | Operação atômica no Resource Manager |

---

## 47. Windows Considerations

O Cortex roda em **desktop Windows**. O Windows é **ambiente real de execução**, não detalhe. As decisões abaixo são requisitos de comportamento; o mecanismo exato é escolhido na implementação conforme a tecnologia do repositório.

### 47.1 Subprocessos e árvores de processos

- Windows **não tem** o mesmo modelo de sinais/process groups do POSIX. Encerrar o processo pai **não encerra** automaticamente os filhos.
- É obrigatório ter um **mecanismo de controle de árvore** (por exemplo, agrupar o processo e seus descendentes numa unidade controlável, ou enumerar e encerrar descendentes de forma confiável) para: encerrar tudo ao parar um agente; encerrar tudo quando o Cortex fecha; evitar órfãos.
- Preferir um mecanismo em que, **se o Cortex morrer, o SO encerre os filhos** (kill-on-close semantics), mitigando órfãos após crash.
- Término em duas fases: solicitar encerramento cooperativo → aguardar → forçar sobre a árvore.

### 47.2 Handles

- Vazamento de handles degrada o sistema. Fechar stdin/stdout/stderr e handles de processo em **todos** os caminhos (sucesso, erro, cancelamento).
- Evitar manter handles abertos para processos já encerrados.

### 47.3 Caminhos (paths)

- Separadores `\` e `/`; letras de unidade; caminhos UNC; **limite de comprimento** de caminho (relevante com worktrees profundas) — preferir diretórios curtos para worktrees.
- Case-insensitive por padrão: comparação de caminhos para ownership/locks deve **normalizar** (case, separadores).
- Espaços e caracteres especiais em caminhos: sempre tratar argumentos sem concatenação ingênua de strings.
- Não assumir comandos POSIX em caminhos críticos.

### 47.4 PATH e resolução de executáveis

- O PATH visto por um app desktop pode **diferir** do PATH do terminal do usuário (variáveis de usuário/sistema, shell profiles, gerenciadores de versão). `doctor` deve diagnosticar isso.
- Executáveis podem ser `.exe`, `.cmd`, `.bat`, `.ps1` ou shims (instalações via gerenciadores de pacote): a resolução e a forma de execução (invocação direta vs via shell) devem ser explícitas e testadas.
- Permitir **caminho explícito configurável** do runtime.

### 47.5 Shell

- Evitar executar via shell quando uma invocação direta é possível (menos processos, menos risco de injeção, menos problemas de quoting).
- Quando for necessário shell (cmd/PowerShell), tratar quoting/escape com biblioteca/rotina confiável; nunca montar comandos por concatenação com entrada não confiável.
- Não depender de comandos encadeados desnecessariamente.

### 47.6 Encoding

- Saída de processos pode vir em code pages diferentes do UTF-8. Definir e testar decodificação; tratar bytes inválidos sem quebrar o pipeline.
- Normalizar quebras de linha e sequências de controle (ANSI) para exibição/armazenamento.
- Garantir UTF-8 nos arquivos do Cortex (config, journal).

### 47.7 stdout/stderr e pseudo-terminais

- Ler stdout e stderr **continuamente e em paralelo**, para evitar deadlock por buffer cheio.
- CLIs interativas podem exigir **terminal/pseudoconsole** para comportar-se bem (cores, prompts). A decisão (pipes vs pseudoconsole) é do adapter e pode variar por runtime; o Process Manager precisa suportar ambas as estratégias com lifecycle controlado.
- Preservar ordem aproximada de eventos entre stdout/stderr quando a UI exigir.

### 47.8 Sinais e interrupção

- Não há `SIGTERM/SIGINT` nativos como no POSIX; "interromper" uma CLI pode requerer mecanismos específicos (eventos de console, escrever uma sequência no terminal, ou mecanismo do próprio runtime).
- A capability `interrupt` é, portanto, **dependente do runtime e confirmada**, não presumida.

### 47.9 Término de processos

- Encerramento gracioso nem sempre existe; o fallback é terminação forçada da árvore.
- Validar PID + start_time antes de qualquer terminação (reutilização de PID).

### 47.10 Bloqueio de arquivos

- Windows bloqueia arquivos abertos: apagar/renomear/mover pode falhar se qualquer processo (agente, antivírus, indexador, editor) estiver usando. Remover worktrees e logs exige **retry curto com backoff**, e falha clara quando persistir.
- Escrita atômica (temp + rename) deve considerar semântica de rename do Windows.
- Atenção a antivírus/Defender que podem escanear diretórios com muitos arquivos (worktrees), afetando I/O.

### 47.11 Git no Windows

- Normalização de fim de linha (CRLF/LF) pode gerar diffs falsos; respeitar configuração do repositório.
- Caminhos longos e permissões; `git worktree` funciona, mas remoção de worktree com arquivos bloqueados exige cuidado.
- Credenciais do Git (credential manager) são do usuário: o Cortex não deve extraí-las nem logá-las.

### 47.12 CPU e RAM

- Um desktop Windows típico do usuário tem recursos limitados e roda outros programas. Os defaults de concorrência devem ser **conservadores**.
- Medir por processo/árvore quando disponível; tratar ausência como desconhecido.
- Considerar pressão de memória do SO (paging) como sinal de proteção: reduzir admissão.

### 47.13 Ciclo de vida do app e energia

- Suspensão/hibernação do computador: ao retomar, processos podem ter morrido ou mudado; o Supervisor deve reconciliar.
- Logoff/shutdown: encerrar com graça dentro do tempo limite do SO.
- Múltiplas instâncias do Cortex: prevenir (lock de instância) ou definir semântica clara para evitar dois "donos" dos mesmos agentes.

### 47.14 Permissões e UAC

- Não exigir privilégios elevados para operação normal.
- Diretórios de dados do Cortex em locais graváveis do usuário (perfil do usuário), não em diretórios protegidos.
- Diagnosticar falhas de permissão com mensagens claras.

---

## 48. Performance

### 48.1 Princípios de otimização

1. **Medir antes de otimizar**, mas **projetar para não criar o problema**: a maior parte do desempenho do Cortex vem de *não fazer* (não criar processo, não pollar, não copiar buffer).
2. **Processos são o recurso mais caro** — tudo o mais é barato em comparação.
3. **Orientado a eventos** em vez de polling.
4. **Limites em tudo que cresce** (buffers, logs, filas, histórico, contexto).
5. **Trabalho pesado fora da thread/loop da UI.**
6. **Dados derivados são projeções**; recompute apenas o necessário.

### 48.2 Riscos e mitigação

| Risco | Mitigação |
| --- | --- |
| **Processos demais** | Admission control, limite, liberação por ociosidade, processo persistente por agente (seção 12.7) |
| **Polling agressivo** | Eventos/watchers; intervalos moderados e configuráveis; um timer central agrupado; backoff em verificações |
| **RAM excessiva** | Ring buffers por agente; truncamento; streaming para disco com rotação; não duplicar logs em múltiplas camadas |
| **Logs infinitos** | Rotação, retenção por idade/tamanho, truncamento de payloads |
| **Eventos excessivos** | Coalescência, canais separados para alto volume, amostragem de marcos, persistir apenas relevantes |
| **Contexto gigante** | Orçamento por camada, resumos, referências em vez de cópia (seção 21) |
| **UI lenta** | Virtualização de listas/logs, throttling de atualização, agregação de eventos, evitar re-render global, cálculos fora da UI |
| **I/O desnecessário** | Escritas em lote (batch) no journal; evitar reler arquivos; caches com invalidação clara; evitar `git status` frequente em repositórios grandes |
| **Watchers duplicados** | Um watcher por recurso compartilhado, com múltiplos consumidores |
| **Persistência custosa** | Snapshots periódicos + journal incremental; evitar serializar o mundo a cada evento |
| **Git custoso** | Operações Git sob demanda e com timeout; worktrees limitadas |
| **Startup lento** | Inicialização incremental; recovery rápido (apenas o necessário); carregar lazy o que não é crítico |

### 48.3 Orçamentos de desempenho (referências qualitativas)

- A UI deve permanecer responsiva mesmo com agentes saturando CPU.
- Start de um agente não deve bloquear o Core.
- Um agente barulhento (muita saída) não pode degradar os demais.
- O Cortex em repouso deve consumir muito pouco (sem timers rápidos).

(Números concretos devem ser medidos e definidos pela equipe; este documento não os inventa.)

---

## 49. Scalability

### 49.1 O que "escalar" significa aqui

Não é só "centenas de agentes". É manter o sistema **estável, responsivo e compreensível** à medida que crescem várias dimensões:

| Dimensão | Desafio | Estratégia |
| --- | --- | --- |
| **Número de projetos** | Isolamento, carga de estado | Estado particionado por projeto; carregamento lazy; cotas por projeto |
| **Agentes cadastrados** | UI e persistência | `max_agents` alto; paginação; lista virtualizada; agentes sem processo são baratos |
| **Agentes executando** | Recursos físicos | Admission control; fila; `max_concurrent_agents` conservador |
| **Tarefas** | Tamanho do grafo, consulta | Índices por estado/dependência; avaliação incremental de elegibilidade (só recalcula afetados) |
| **Eventos** | Volume do journal | Coalescência, retenção, compactação, partição por tempo/projeto |
| **Mensagens** | Spam, filas longas | Rate limit, TTL, deduplicação, referências a artefatos |
| **Logs** | Disco/RAM | Rotação, limites por agente, truncamento |
| **Runtimes** | Diversidade | Adapters isolados, registro extensível, suíte de contrato |
| **Processos** | Handles/memória | Limite e liberação; árvore controlada |
| **Contextos** | Tokens e armazenamento | Camadas, resumo, expiração, referências |
| **Worktrees** | Disco/I/O | Limite de worktrees ativas, cleanup, recovery |
| **Observabilidade** | Séries temporais | Amostragem, agregação, retenção |

### 49.2 Princípios

1. **Crescimento sublinear de custo por entidade ociosa.** Entidade sem atividade custa quase nada.
2. **Consultas paginadas e filtráveis** em todas as listas.
3. **Estruturas incrementais** (reavaliar apenas o que mudou) em vez de varreduras completas.
4. **Backpressure explícito** entre produtores e consumidores.
5. **Degradação graciosa:** sob carga, o sistema reduz admissão, agrega eventos e simplifica a UI, em vez de falhar.
6. **O gargalo declarado é a máquina do usuário**, não a arquitetura: o Cortex deve ser honesto sobre limites de hardware.

### 49.3 Fora de escopo de escala

Distribuição multi-máquina, filas externas e banco de dados de servidor não são necessários nem planejados na V1–V2 (possibilidade futura, seção 66). A arquitetura (portas, eventos, IDs estáveis) **não impede** essa evolução.

---

## 50. Extensibility

### 50.1 Princípio

Extensão é feita **adicionando** peças registradas, não **modificando** o Core. Se uma extensão exige mudar o Core de forma ampla, o ponto de extensão está mal desenhado.

### 50.2 Como adicionar...

| Extensão | Passos | Onde NÃO mexer |
| --- | --- | --- |
| **Novo runtime** | Implementar `AgentRuntime`; declarar capabilities; testes de contrato; registrar; incluir no `doctor` | Scheduler, Router, State Machine, UI (exceto para strings de exibição derivadas do registry) |
| **Nova capability** | Registrar no catálogo (nome, descrição, atributos, como verificar); adapters que a suportam a declaram; Router/Permission/UI consultam o registry | Lógica específica de runtimes no Core |
| **Novo provider/modelo** | Expor via `models()` do adapter; metadados (contexto máx., custo se houver telemetria) | Router (usa metadados genéricos) |
| **Novo hook** | Definir trigger (evento do catálogo), filtro, ação tipada; registrar | Core de eventos |
| **Nova action de hook** | Registrar tipo de ação com schema e classificação de risco | Hooks Engine (apenas registro) |
| **Nova policy** | Definir regra (escopo, prioridade, efeito); avaliada pelo Policy Engine | Chamadores (continuam consultando o engine) |
| **Novo tipo de evento** | Registrar no catálogo (nome `dominio.acao`, schema versionado, retenção); publicar | Event Bus |
| **Nova integração (ex.: issue tracker)** | Adapter/porta própria na infraestrutura; eventos/ações via contratos existentes | Domain (exceto novas portas, se necessário) |
| **Novo comando CLI / tool MCP** | Camada fina sobre caso de uso existente (ou novo caso de uso no Application Layer) | Regras de negócio na superfície |
| **Nova skill** | Manifesto + registro | Core |
| **Novo behavior** | Definir schema e ponto de decisão que o consome | Hardcode em componentes |

### 50.3 Contratos versionados

- `AgentRuntime` tem versão de contrato.
- Eventos têm `schema_version`.
- Snapshots persistidos têm versão de schema com migração.
- Mensagens têm versionamento de payload por `type`.
- Mudança incompatível = nova versão + período de coexistência/migração; **nunca** quebra silenciosa.

### 50.4 Pontos de extensão (registries)

Runtime Registry, Capability Registry, Event Type Catalog, Action Registry (hooks), Policy/Rule Registry, Skill Registry, Behavior Schema Registry, Diagnostic Check Registry (novas verificações no `doctor`).

### 50.5 Estabilidade de API interna

Interfaces entre UI, Core, CLI, MCP e runtimes são **pequenas, estáveis e documentadas**. Antes de alterar uma API, localizar todos os consumidores; migrar quando indispensável; evitar *breaking changes* silenciosas.

---

## 51. Data Flow

Fluxos **canônicos**. Etapas que pertencem a sessões futuras são implementadas na forma simplificada da sessão atual, preservando a ordem lógica. Na V1.0 não existem Task/Execution: valem 51.1, 51.2 e 51.10–51.11.

### 51.1 Criar agente

1. Superfície envia `CreateAgent(spec)` com `correlation_id`.
2. Application valida (nome, runtime no registry, projeto, `max_agents`); Permission verifica `agent.create`.
3. Core gera `agent_id`, estado `CREATED`, capabilities efetivas; Persistence grava atomicamente; `agent.created`.
4. A UI atualiza a lista. **Nenhuma Session nem Process é criado.**

### 51.2 Iniciar agente (ativação)

1. `StartAgent(agent_id)` chega; serialização por Agent. Se já `STARTING/READY/BUSY`, retorna o estado atual (idempotente).
2. Resource Manager: reserva de slot (V1.0: ligada à Session interativa; V2: ligada à Execution). `queued` mantém o Agent em `CREATED/STOPPED` com motivo visível.
3. Agent `STARTING`; Agent Manager chama `AgentRuntime.start(spec)`.
4. Adapter pede ao Process Manager o Process (owner = Session); registra PID e `start_time`; abre a Session (`OPENING→ACTIVE`).
5. Adapter detecta "pronto"; Agent `READY`; `agent.ready`; Supervisor passa a observar.
6. Falha em qualquer passo: encerrar o que foi criado, liberar a reserva, Agent `FAILED`/`CRASHED` com causa, erro estruturado.

### 51.3 Executar uma Task

1. Task `READY` (dependências cumpridas) → Orchestrator pede routing.
2. Router devolve `RoutingDecision` (selecionado + fallbacks + exclusões).
3. Scheduler: elegibilidade, política, **cria Execution `CREATED→QUEUED`**, pede reserva ao Resource Manager.
4. Admitida: Execution `ADMITTED`; Isolation Policy resolve o workspace (shared/locks/worktree/readonly); Context Manager monta o envelope.
5. Execution Manager: `STARTING`; Agent Manager seleciona (ou ativa, fluxo 51.2) um Agent `READY` e vincula a Session (nova, salvo política de reuso/resume).
6. Agent `READY→BUSY`; Execution `RUNNING`; Task `RUNNING`; o Core envia o `command` com a Task pelo adapter.
7. Durante a execução: eventos `agent.tool_called/file_changed/message` (com `execution_id`); Supervisor e Loop Detector observam; permissões avaliadas em ações sensíveis.
8. Conclusão: adapter reporta fim; resultado validado → Execution `COMPLETED`; Task `COMPLETED` (ou `REVIEWING`, fluxo 51.8).
9. Libera reserva e locks; o binding é encerrado; Agent `BUSY→READY` (ou `STOPPING` se `ephemeral`); Orchestrator avança o grafo.

### 51.4 Delegar Task

1. Agent A (em uma Execution) envia `request(delegate)` pelo Message Bus.
2. Validação (remetente, rate limit, dedupe, permissão `agent.delegate`, limites).
3. Orchestrator cria **Task filha** (`owner=A`, `parent_task_id`, dependência no grafo, `correlation_id` herdado).
4. Segue 51.3 para a Task filha (qualquer Agent elegível, inclusive outro).
5. A Execution de A fica `WAITING(agent_reply)` se depender do resultado.
6. Ao concluir a Task filha, `response` com referência ao artefato volta a A; sua Execution retoma `RUNNING`.

### 51.5 Spawn

1. Agent pai envia `Spawn Request` (motivo, task, capabilities).
2. Policy → Resource → Capability → Permission (approval se necessário; a Execution do pai fica `WAITING(approval)`).
3. Aprovado: Core cria a **Task filha** (`spawn_depth+1`, permissões ⊆ pai, orçamento herdado).
4. Router → Scheduler → Execution (51.3); Agent executor reutilizado ou criado `ephemeral`.
5. Resultado devolvido ao pai; cleanup (Agent ephemeral, worktree, cotas).
6. Negado: `response(denied, reason, suggestion)`; tentativas contam para rate limit.

### 51.6 Mensagem entre agentes

1. A cria `Message` (recipient B, type, payload, `correlation_id`).
2. Message Bus valida destinatário/projeto/estado; aplica rate limit, dedupe, prioridade, tamanho; rejeição vira registro + `message.rejected` + `error` ao remetente.
3. Aceita: entra na inbox de B; entrega quando B tem Execution em estado que aceita; `message.delivered`.
4. B responde (`reply_to`, mesmo `correlation_id`); cadeias têm profundidade máxima.

### 51.7 Falha e retry

1. Detecção: Process Manager (`process.crashed`), Supervisor (stall/timeout), Adapter (erro) ou Resource Manager (violação).
2. Process/Session/Execution transitam pelas suas máquinas (9.7); Execution `FAILED` ou `CRASHED`, com `cause`.
3. Libera reserva, locks; Process Manager garante a limpeza da árvore; Agent: `READY` (falha lógica) ou `CRASHED` (restart limitado/crash loop).
4. Supervisor classifica (`failure_class`); Orchestrator aplica a `retry_policy` **à Task**.
5. Retryable e seguro: Task `READY` (`attempt+1`) → Router (pode escolher fallback/outro Agent) → Scheduler → **nova Execution**; histórico da anterior preservado.
6. Esgotado/fatal/inseguro: Task `FAILED` ou `BLOCKED`; dependentes bloqueados; incidente; ações ao usuário.
7. Tudo correlacionado na timeline da Task.

### 51.8 Review

1. Execution `COMPLETED` e política exige review → Task `REVIEWING`; `task.review_requested`.
2. Orchestrator cria Task `review` (dependência), com requisito "revisor ≠ autor" e isolamento `readonly`.
3. Veredito estruturado: `approve` → Task original `COMPLETED` (ou segue para merge); `request_changes` → Task `RUNNING` com nova Execution, limitada por `max_review_rounds`.
4. Discordância persistente: escalar ao usuário.

### 51.9 Merge

1. Pré-condições: review aprovado, testes na worktree, sem pendência de permissão; permissão de merge (risco/modo).
2. Merge serializado no branch alvo, seguindo a ordem do grafo; conflito → Task `integration` com ownership exclusivo.
3. Testes pós-merge; falha → Task de correção ou rollback por política.
4. Cleanup de worktree/branch quando seguro; liberação de locks.

### 51.10 Recovery (startup)

Seção 31.2: carregar estado, reconciliar Process → Session → Agent → Execution → Task → Resources → Worktrees/Locks, tratar órfãos, emitir `core.recovery_completed`, só então aceitar comandos de execução.

### 51.11 Shutdown

1. `core.shutdown_started`; modo `Drain`: rejeitar novas Executions.
2. Para cada Execution ativa: política (aguardar curto / interromper / cancelar); Executions viram `CANCELLED` (ou `CRASHED(cortex_shutdown)` se forçadas) e as Tasks retornam a `READY`.
3. Agents `STOPPING → STOPPED`; Sessions fechadas; Processes encerrados em duas fases com timeout global.
4. Fechar handles, watchers, timers, subscriptions; persistir estado final; verificar ausência de filhos; encerrar.

---

## 52. Lifecycle completo de um objetivo

```text
Project Created → User Objective → Planner → Proposed Task Graph → Graph Validator → Approved Task Graph
 → Orchestrator (Tasks READY) → Router → Scheduler → Execution (admitida)
 → Agent + Runtime Session → Process → Execução (+ Comunicação, File Changes)
 → Execution COMPLETED → Review → Merge → Testes → Task COMPLETED → Objetivo concluído
```

| Fase | Componentes | Resultado |
| --- | --- | --- |
| Projeto e objetivo | Application, Persistence, Git Manager, Diagnostics | `project_id`, objetivo com `correlation_id` |
| Planejamento e validação | Planner, Graph Validator, Task Graph | DAG aprovado |
| Coordenação | Orchestrator | Tasks `READY` quando dependências cumpridas |
| Seleção e agendamento | Router, Scheduler, Resource Manager, Isolation Policy | Executions `ADMITTED` com workspace |
| Execução | Agent Manager, Adapter, Process Manager, Supervisor | Executions `RUNNING`; eventos de atividade |
| Comunicação e isolamento | Message Bus, Context Manager, File Ownership, Git Manager | Mensagens rastreadas; mudanças isoladas |
| Verificação e integração | Tasks de review/integration, Permission System | Review aprovado; merge; testes |
| Conclusão | Orchestrator, Observability | Tasks `COMPLETED`; recursos liberados; timeline completa |

Falhas seguem o failure model (seção 45); em qualquer fase o usuário pode intervir (pausar, aprovar, cancelar, reroutear).

---

## 53. Example Scenarios

### 53.1 A — "Construir uma API Python"

1. Planner propõe `Design → {Persistência, Endpoints} → Testes → Integração → Review`; o Graph Validator aprova.
2. `Design` roda sozinho (Execution #1). Ao concluir, `Persistência` e `Endpoints` ficam `READY`.
3. Com `max_concurrent_agents = 2`, ambos rodam em paralelo; `Testes` aguarda. A Isolation Policy usa `worktree` (escopos desconhecidos) ou `locks` (`app/db/**` × `app/api/**` disjuntos).
4. `Endpoints` pede o contrato do repositório (`request(context)`); recebe uma referência ao artefato de `Persistência`.
5. `Integração` roda quando ambos `COMPLETED`; merge serializado; Review por runtime diferente do autor.

### 53.2 B — Backend e frontend em paralelo

Grafo `Contrato → {Backend, Frontend} → Integração`. Dois Agents executam em paralelo (pastas diferentes → `locks`); o terceiro slot fica livre para review. Se `Backend` falha definitivamente, `Integração` fica `BLOCKED` com a causa "dependência falhou".

### 53.3 C — Retry com troca de runtime (Task ≠ Execution ≠ Agent ≠ Process)

1. Task `Implementar autenticação` `READY`. Router escolhe `backend-01` (Claude Code).
2. **Execution #1** `ADMITTED→RUNNING`; o Process fica sem atividade; o Supervisor interrompe e encerra a árvore. Process `KILLED`, Session `CLOSED`, **Execution #1 `FAILED(stalled)`**, `backend-01` volta a `READY`.
3. Orchestrator aplica a `retry_policy`: falha retryable, tentativa 2 de 3. Task volta a `READY` (a Task **não** falhou).
4. Router, com a falha registrada, devolve fallback: `backend-02` (Codex). Scheduler cria **Execution #2** em worktree limpa a partir de `base_ref`.
5. Execution #2 `COMPLETED` → Task `COMPLETED`. `backend-01` e `backend-02` continuam existindo; Process e Session da #1 já não existem.
6. A timeline da Task mostra as duas Executions, a decisão de fallback e o motivo.

### 53.4 D — Dois agentes querem o mesmo arquivo

`agent-a` tem lock de escrita em `src/config.py`. `agent-b` solicita o mesmo → `file.conflict_detected`. Política: se `agent-b` está em worktree própria, segue e o conflito é tratado no merge (Task `integration`); se compartilham workspace, a Execution de B fica `WAITING(lock)` com timeout; no limite, `ask-human`. Locks de A são liberados no fim da Execution ou se o Process morrer.

### 53.5 E — Um agente solicita outro (spawn)

`agent-impl` pede um revisor de segurança. Policy permite (profundidade 1 ≤ máximo), há vaga, capability confirmada; `agent.spawn` exige approval em Assisted e o usuário aprova. O Cortex cria uma **Task filha** (`parent_task_id`), o Router escolhe um executor (um Agent `READY` elegível ou um `ephemeral` novo), com permissões ⊆ pai. A Execution da filha roda; o resultado volta como `response`; o Agent ephemeral é removido. Negado: `agent-impl` recebe `denied` + sugestão e não insiste.

### 53.6 F — O Cortex reinicia

1. Três Executions ativas; o Cortex é encerrado abruptamente.
2. No boot, o Recovery confronta Process (PID + `start_time` + marker), Session, Execution, Task, locks e worktrees (matriz 31.3).
3. Executions sem Process confirmado → `CRASHED(cortex_restart)`; Agents `CRASHED`; reservas e locks liberados; Tasks → `READY` (retry seguro, worktree preservada) ou `BLOCKED` (retry destrutivo).
4. O Cortex não religa tudo de uma vez: retoma escalonado ou aguarda o usuário. Approvals e mensagens pendentes continuam; nenhuma Execution é duplicada.

### 53.7 G — O runtime não suporta uma capability

Task exige `interactive_input` e `git`; o usuário (MANUAL) escolheu o runtime X, que não confirma `git`. O Router recusa com explicação e lista candidatos válidos; em POLICY/AUTO já teria excluído X com motivo. Sem candidatos: Task `BLOCKED` com remediação. A UI desabilita controles não suportados.

### 53.8 H — Recursos saturados

RAM acima do soft threshold → `resource.pressure`; novas Executions ficam `QUEUED` com motivo; agentes `READY` ociosos têm o Process liberado (Agent segue existindo); acima do hard threshold: sem admissão e sugestão de parar Executions de menor prioridade (nunca mata sem política). Se o SO mata processos por OOM, o Supervisor trata como crash e reduz a concorrência antes de novas tentativas.

### 53.9 I — Loop edit → test → fail

Assinatura de erro repetida 5 vezes sem progresso → `loop.confirmed`. Ação padrão do behavior (Assisted): interromper e perguntar. O usuário escolhe `change-agent`: Execution #1 `CANCELLED`, Task `READY`, Router escolhe fallback, **Execution #2** em worktree limpa e contexto resumido. Segundo loop: `abort` da Task com relatório.

---

## 54. V1.0

### 54.1 Propósito e escopo

**Provar que o Cortex existe como aplicação desktop, mantém agentes e controla pelo menos um runtime real.** A V1.0 é deliberadamente pequena e **não herda complexidade da V2**:

```text
Project · Agent · Runtime (um adapter) · Runtime Session (interativa, sem Execution) · Process · UI · persistência básica · lifecycle básico
```

Modelo na V1.0: não existem Task nem Execution. O Agent usa o subconjunto `CREATED → STARTING → READY → STOPPING → STOPPED` mais `FAILED/CRASHED`; o Process usa seu ciclo completo. O modelo de domínio já respeita as fronteiras (Agent ≠ Session ≠ Process), de modo que Task/Execution entram depois sem reescrever nada.

### 54.2 Sessões 1–5 e resultado esperado

Sessões: 1 fundação (camadas, entrypoint, config, logging, lifecycle); 2 UI inicial; 3 agentes (modelo, CRUD, persistência); 4 primeiro runtime real; 5 controle básico (start/stop/restart idempotentes, ownership, limite básico de processos, interface de runtime).

Ao fim da V1.0 é verdade que: (1) o usuário cria um Agent e vê o **estado real**; (2) inicia-o e um CLI real roda como Process controlado; (3) envia entrada e vê stdout/stderr; (4) para e reinicia preservando identidade/configuração, **sem órfãos**; (5) existe e é respeitado um **limite básico de processos**; (6) reiniciar o Cortex preserva as definições de Agents; (7) falhas (executável ausente, processo morreu) têm mensagens operacionais; (8) o código está em camadas, com `AgentRuntime` mínimo e eventos básicos, sem acoplar UI a CLIs.

### 54.3 O que NÃO pertence à V1.0

Task, Execution, Task Graph, Planner, Scheduler, Orchestrator, Supervisor; routing; Message Bus; MCP; skills, hooks, behaviors; spawning, permissions completas, autonomy; worktrees, ownership, loop detection; journal e recovery avançado; Resource Manager completo e dashboard; múltiplos runtimes completos; CLI do Cortex; métricas simuladas na UI. A V1.0 pode **preparar** (interfaces pequenas, eventos básicos, limite de processos), nunca **antecipar**.

---

## 55. V1.5

### 55.1 Propósito e escopo

**Plataforma capaz de receber coordenação externa, trabalhar com múltiplos runtimes, distribuir tarefas e configurar skills, hooks e routing**, sem as garantias fortes da V2:

```text
MCP · múltiplos runtimes · orquestração básica · mensagens básicas · skills · hooks · behaviors · routing básico · CLI · docs · landing
```

### 55.2 Modelo na V1.5

- **Task** existe (sessão 8) com ciclo simples (`CREATED/READY/RUNNING/COMPLETED/FAILED/CANCELLED`), atribuída a **Agents existentes**; sem spawn, sem Planner LLM (tasks criadas pelo usuário/Orchestrator simples), sem Scheduler formal.
- **Execution** é conceito desde já, mas **componente formal só na V2**: a Task guarda sua tentativa corrente/histórico em uma estrutura **com os mesmos campos** de Execution (agente, runtime, início/fim, resultado, causa). A V2 a extrai como entidade de primeira classe sem mudar contratos externos.
- Event Bus simples (em memória); persistência de Domain State; sem journal.
- Routing básico (manual/policy simples) com decisão registrada; Message Bus básico (schema, inbox/outbox, rate limit simples).

### 55.3 Como a V1.5 prepara a V2

| V1.5 entrega (simples) | V2 (garantias fortes) |
| --- | --- |
| Task + tentativa embutida | Execution Model, Execution Manager |
| Orchestrator simples | Planner + Graph Validator + Task Graph + Scheduler + Supervisor |
| Adapters funcionais | `AgentRuntime v2`, capability negotiation, session binding |
| Limite básico de processos | Process/Resource Manager completos, admissão por Execution |
| Message Bus básico | Context Manager e comunicação multiagente com limites |
| Routing básico | Capability Registry + Policy Engine |
| Permissões básicas no MCP | Permission System + Autonomy + Spawning |
| Eventos em memória | Journal, replay, backpressure |
| Logs simples | Observability, Timeline, Dashboard |

**Regra:** a V1.5 deixa pontos de extensão (interfaces, eventos, IDs, correlation) para que a V2 enriqueça implementações **sem reescrever consumidores**. Componentes V2 **não** são implementados antecipadamente apenas porque este Plan os descreve.

---

## 56. V2 — Control Plane

### 56.1 Escopo

**Control plane robusto** para execução, coordenação, recuperação, isolamento, autonomia e observabilidade:

```text
Execution model · Planner/Graph Validator · Task Graph · Scheduler · Supervisor · Resource Manager · Context Manager
Advanced Message Bus · Isolation (Worktrees, Ownership) · Loop Detection · Capability Registry · Advanced Router
Spawning · Permissions · Autonomy · Recovery · Observability · Timeline
```

### 56.2 Princípios inegociáveis (do TODO)

Core predominantemente determinístico · mais agentes cadastrados não significa mais processos ativos · falhas de um agente não derrubam o Cortex · estado importante sobrevive a reinício · recursos têm limites explícitos · spawning controlado pelo Cortex · comunicação por contratos observáveis · o sistema explica o que aconteceu · LLM não substitui scheduler, lock, permission, retry ou resource accounting.

### 56.3 Grandes áreas

| Área | Componentes | Garantia |
| --- | --- | --- |
| **Execution** | Process Manager, Adapters v2, Agent/Task/Execution/Process lifecycles, Session binding | Todo trabalho roda como Execution rastreável sobre Process com owner e término seguros |
| **Orchestration** | Planner, Graph Validator, Orchestrator, Task Graph, Router, Scheduler | Objetivos viram DAGs validados e executados com dependências, paralelismo, retries e cancelamento determinísticos |
| **Context** | Context Manager | Contexto mínimo suficiente, rastreável, dentro do orçamento |
| **Communication** | Event Bus, Message Bus | Contratos observáveis, limites anti-spam, correlação |
| **Isolation** | Isolation Policy, File Ownership, Git Worktrees | Trabalho paralelo não se atropela; isolamento suficiente, não máximo |
| **Intelligence** | Planner (LLM), Router, Capability Registry, Policy Engine | Propostas e seleção explicáveis; LLM só aconselha |
| **Security** | Permission System, Autonomy, quotas, Spawn protocol | Ações sensíveis autorizadas e auditadas |
| **Recovery** | Persistence, Recovery, Supervisor, Diagnostics | Estado reconciliado em todas as camadas |
| **Observability** | Logs, métricas, Timeline centrada na Task, Dashboard, incidentes | Reconstrução do que aconteceu e por quê |
| **Resource Management** | Resource Manager, admission control por Execution | A máquina não é saturada |

### 56.4 Como se encaixam

```text
                    Observability (timeline por Task, métricas, incidentes)
                                  ▲ eventos
 Intelligence ─► Orchestration ─► Resource Mgmt ─► Execution
 (Planner/Router)  (Graph/Orchestrator/Scheduler)  (admissão)     (Agent·Session·Process)
        ▲                │                              ▲                │
     Security ◄── Communication ◄──── Isolation ◄──── Recovery ◄────────┘
 (Permissions)   (Event/Message Bus)   (Policy/Worktrees)  (Persistence/Supervisor)
                                  ▲
                               Context
```

Intelligence propõe · Orchestration coordena e decide quando · Resource Management admite · Execution executa · Isolation protege o workspace · Security autoriza · Communication conecta · Context informa · Recovery repara · Observability explica.

---

## 57. Sessões do TODO — objetivos arquiteturais

Para cada sessão: **objetivo**, **componentes**, **resultado esperado**, **dependências**, **impacto** e **o que deve ser verdade depois**. Critérios de aceitação, testes e fora de escopo estão no `TODO.md`; em conflito de *escopo*, vale o TODO (seção 64).

> Algumas capacidades têm versão simples na V1.5 e forte na V2 (adapters 7→18, routing 12→22, comunicação 9→20, orquestração 8→19). A sessão posterior **evolui** o que a anterior criou, nunca cria um segundo mecanismo. Os conceitos Task/Execution/Session/Process entram assim: Agent/Session/Process na V1.0 (S3–S5); Task em S8; formalização das máquinas de estado e do Process Manager em S16; **Execution, Execution Manager, Planner/Graph Validator e Scheduler formais em S19**.

### V1.0

- **S1 Fundação.** *Componentes:* composition root, config, logger, storage mínimo, lifecycle. *Resultado:* app inicia, valida config, loga, persiste o essencial, encerra limpo. *Dep.:* nenhuma. *Impacto:* fixa as fronteiras de camada. *Verdade depois:* entrypoint único; UI não acessa persistência; erro de config acionável; decisões tecnológicas registradas.
- **S2 Interface inicial.** *Componentes:* shell, sidebar, empty state, add-agent, status. *Resultado:* lista/cria Agents mostrando estado real. *Dep.:* S1, S3. *Verdade depois:* nenhuma métrica ou estado simulado; UI sem regra de negócio.
- **S3 Gerenciamento de agentes.** *Componentes:* Agent model, repositório, lifecycle básico, validação. *Resultado:* Agent com ID estável, `display_name` separado, runtime, config, estado. *Dep.:* S1. *Verdade depois:* criado ≠ iniciado; transições validadas; Agent é entidade independente de Session/Process.
- **S4 Primeiro runtime.** *Componentes:* primeiro adapter, process I/O, Session interativa, logs. *Resultado:* CLI real inicia, recebe entrada, emite stdout/stderr separados, encerra. *Dep.:* S1–S3. *Verdade depois:* um Process pertence a uma Session/Agent; sem handlers vivos após término; não é mock.
- **S5 Controle básico.** *Componentes:* start/stop/restart, ownership, cancelamento, limite de processos, interface de runtime. *Resultado:* ações idempotentes; sem duas instâncias acidentais. *Dep.:* S4. *Impacto:* embrião de Process/Resource Manager e de `AgentRuntime`; fecha a V1.0. *Verdade depois:* UI não codifica CLIs; eventos básicos existem.

### V1.5

- **S6 MCP.** *Componentes:* MCP server, tools, schemas, authorization básica, event bridge. *Resultado:* ferramentas pequenas sobre comandos do Core. *Dep.:* V1.0. *Verdade depois:* mesmos casos de uso do Core; nada administrativo sem permissão; falha do MCP não quebra o startup.
- **S7 Runtime adapters.** *Componentes:* `AgentRuntime`, Claude Code/Codex (reais, se instalados), OpenCode opcional, capability discovery. *Dep.:* S4–S5. *Verdade depois:* Core não testa strings de CLI; ausência de um CLI não é fatal.
- **S8 Orquestração básica.** *Componentes:* Task model, Orchestrator simples. *Resultado:* objetivo → Tasks simples delegadas a Agents existentes; falhas propagadas. *Dep.:* S3, S5, S7. *Impacto:* nasce Task ≠ Process (e Task ≠ Agent). *Verdade depois:* sem spawn; sem LLM em decisões determinísticas; Task sem Agent antes do routing; tentativa registrada com os campos de Execution.
- **S9 Comunicação.** *Componentes:* Message Bus, inbox/outbox, correlation, prioridades. *Dep.:* S6, S8. *Verdade depois:* agentes não falam diretamente; sem auto-resposta ilimitada; rejeições registradas.
- **S10 Skills globais.** *Componentes:* registry, precedência global → projeto → agente. *Dep.:* S3, S7. *Verdade depois:* nada sobrescreve silenciosamente; runtime recebe só skills ativas.
- **S11 Hooks e behaviors.** *Componentes:* Hooks Engine, behaviors. *Dep.:* S8–S10. *Verdade depois:* sem recursão; behaviors não contornam permissões críticas.
- **S12 Routing.** *Componentes:* Router, policy básica, fallback, decisão auditável. *Dep.:* S7–S8. *Verdade depois:* filtros duros antes de heurística; sem custo inventado.
- **S13 CLI.** *Componentes:* `cortex` (doctor, project, agent, task, runtime, status). *Dep.:* S3, S5, S7, S8. *Verdade depois:* nenhuma lógica de Core duplicada; sem fonte de verdade conflitante.
- **S14 Documentação.** *Dep.:* S1–S13. *Verdade depois:* docs refletem o estado real; cada problema aponta uma verificação concreta.
- **S15 Landing page.** *Dep.:* S14. *Verdade depois:* só afirmações verificáveis; implementado × roadmap distinguidos.

### V2

- **S16 Core de processos, recursos, estados e eventos.** *Componentes:* Process Manager, Resource Manager, state machines formais (Agent, Process, Session), Event Bus. *Resultado:* owner e resource ID em todo Process; PID reutilizado tratado; fila de admissão; métrica ausente ≠ zero; FAILED ≠ CRASHED; subscribers isolados. *Dep.:* V1.0/V1.5 (evolui, não recria). *Impacto:* base da V2. *Verdade depois:* invariantes das seções 9, 12, 13, 18; transições inválidas rejeitadas.
- **S17 Persistência, Crash Recovery e Diagnostics.** *Componentes:* Domain State versionado, Execution History, Journal, Recovery, Diagnostics. *Dep.:* S16. *Verdade depois:* escrita atômica; recovery idempotente e camada a camada (31.3); diagnóstico acionável; stdout não salvo sem limite.
- **S18 Adapters e integração das CLIs.** *Componentes:* `AgentRuntime v2` (start…models), session binding. *Dep.:* S7, S16–S17. *Verdade depois:* pause/resume não simulados; adapters só traduzem; contrato versionado.
- **S19 Task Graph, Scheduler, Supervisor.** *Componentes:* **Execution model e Execution Manager**, Planner/Graph Validator, Task Graph, Scheduler, Supervisor, retries/timeouts/cancelamento. *Resultado:* ciclos recusados; independentes em paralelo; reserva por Execution; retry cria nova Execution; Supervisor classifica, Orchestrator decide a Task. *Dep.:* S8, S16–S18. *Impacto:* coração da coordenação. *Verdade depois:* Execution é entidade de primeira classe e imutável ao terminar; sem retries infinitos; cancelamento de subgrafo.
- **S20 Context Manager e comunicação multiagente.** *Componentes:* camadas, envelopes, resumos, TTL, ponte com Message Bus. *Dep.:* S9, S10, S19. *Verdade depois:* contexto por referência; contratos exatos não resumidos sem original; contexto fornecido registrado na Execution.
- **S21 Isolamento, Worktrees e Loop Detection.** *Componentes:* Isolation Policy, File Ownership, Git Manager, Loop Detector. *Dep.:* S17, S19, S20. *Verdade depois:* isolamento suficiente (não máximo); worktree em uso nunca removida; loops por assinatura com janela e ações.
- **S22 Capability Registry, Router e políticas.** *Componentes:* Registry (declarada × confirmada), Policy Engine, Router avançado. *Dep.:* S12, S18, S19. *Verdade depois:* nunca rotear para capability inexistente; regra decisória registrada; fallback sem loop.
- **S23 Spawning, Permissions e Autonomy.** *Componentes:* Spawn protocol (Task filha), quotas, Permission System, Autonomy Controller. *Dep.:* S16, S19, S20, S22. *Verdade depois:* Agent pede, não cria; force push/deploy/delete nunca implícitos; crescimento exponencial impossível; MCP e CLI sob o mesmo enforcement.
- **S24 Observability, Dashboard e Timeline.** *Componentes:* métricas, logs, dashboard (Execution-centric), Timeline centrada na Task. *Dep.:* S16–S23. *Verdade depois:* sem custo financeiro sem telemetria; processo ativo ≠ agente cadastrado na UI; histórico por Task preservado.
- **S25 Integração, QA e cenário multiagente.** *Componentes:* todos; E2E e hardening. *Resultado:* objetivo real do usuário ao resultado, ≥2 runtimes (se disponíveis), mensagens, recursos limitados, falha de processo, retry e recovery. *Dep.:* S1–S24. *Verdade depois:* timeline completa; sem órfãos; defaults seguros; invariantes da seção 60 verificadas.

---

## 58. Dependency Map

### 58.1 Cadeia principal (fluxo do trabalho)

```text
User Objective
      ↓
   Planner ──► Proposed Task Graph ──► Graph Validator ──► Approved Task Graph
                                                                   ↓
                                                             Orchestrator
                                                                   ↓
                                                                Router
                                                                   ↓
                                                              Scheduler
                                                                   ↓
                                                              Execution
                                                                   ↓
                                                                Agent
                                                                   ↓
                                                           Runtime Session
                                                                   ↓
                                                               Process
```

### 58.2 Componentes transversais e paralelos (não são uma cadeia linear)

```text
                 ┌────────────── Event Bus (todos publicam; muitos consomem) ─────────────┐
                 │                                                                         │
 Permission System / Policy Engine / Autonomy ── consultados por: Graph Validator, Router,  │
                 │                               Scheduler, Spawn, Message Bus, Hooks        │
 Resource Manager ◄── pedido de reserva por Execution (Scheduler) ──► libera ao terminar     │
 Context Manager  ──► monta o envelope da Execution (antes de STARTING)                      │
 Isolation (Policy, File Ownership, Git Manager) ──► workspace da Execution (antes de STARTING)
 Supervisor       ──► observa Execution/Session/Process; comanda cancel/interrupt via Core   │
 Message Bus      ◄──► Agents (via adapter/MCP); cria Tasks (delegate/spawn) via Orchestrator│
 Persistence      ◄── Domain State, Execution History; Journal (V2) é subscriber do Event Bus│
 Recovery         ──► lê Persistence e reconcilia Process/Session/Agent/Execution/Task/Resources/Worktrees/Locks
 Observability    ──► projeta eventos em Timeline (por Task) e métricas; somente leitura     │
                 └─────────────────────────────────────────────────────────────────────────┘

Superfícies (UI · CLI · MCP) ──► Cortex API ──► casos de uso do Core (mesmo caminho para todas)
Runtime Adapter ──► Process Manager ──► OS          (Adapter nunca chama Scheduler/Policy)
```

### 58.3 Quem depende de quem (resumo)

| Componente | Depende de (portas/serviços) | Nunca depende de |
| --- | --- | --- |
| Planner | Context Manager, LLM (opcional) | Router, Scheduler, Process Manager |
| Graph Validator | Capability Registry, Policy, Permission, limites | LLM |
| Orchestrator | Task Graph, Router, Execution Manager (resultado), Event Bus | Process Manager, Adapters |
| Router | Capability Registry, Policy Engine, health | Resource Manager, Process Manager |
| Scheduler | Resource Manager, Policy/Autonomy, Isolation Policy, Execution Manager | Adapters, Process Manager (direto) |
| Execution Manager | Agent Manager, Resource Manager (reserva), Persistence | Router |
| Agent Manager | Runtime Adapter, Persistence | Scheduler, Policy global |
| Supervisor | Event Bus, Resource Manager (leitura), comandos do Core | Orchestrator internals, Process Manager (direto) |
| Runtime Adapter | Process Manager, `AgentRuntime` | Scheduler, outros adapters |
| Process Manager | SO, Resource probe | Tasks, Policies |
| Recovery | Persistence, Process Manager, Git Manager, Resource Manager | UI |

### 58.4 Dependências de construção (ordem das sessões)

```text
S1 ─ S3 ─ (S2 ∥ S4) ─ S5                    [V1.0: Project · Agent · Session · Process · UI]
                   │
     ┌─────────────┼─────────────┐
     S6 MCP     S7 Adapters   S8 Tasks/Orchestrator básico          [V1.5]
                     │              │
                     │            S9 Mensagens ─ S10 Skills ─ S11 Hooks/Behaviors
                     └──── S12 Routing ─ S13 CLI ─ S14 Docs ─ S15 Landing
S16 Process/Resource/State/Events (evolui S5/S7/S8)             [V2]
 ├─ S17 Persistência/Recovery/Diagnostics
 │    └─ S18 Adapters v2
 │         └─ S19 Execution · Planner/Validator · Task Graph · Scheduler · Supervisor
 │              ├─ S20 Context + comunicação
 │              └─ S21 Isolamento/Worktrees/Loop
 │                   └─ S22 Capability/Router/Policy
 │                        └─ S23 Spawning/Permissions/Autonomy
 │                             └─ S24 Observability ─ S25 Integração/QA
```

### 58.5 Dependências proibidas

Ver 5.4 e 6.5. Atalho: UI → Process Manager/Adapters/Persistence · Scheduler → subprocessos · Router → recursos/processos · Supervisor → decidir o destino da Task · Orchestrator → processos · Adapter → Scheduler/Policy · Hooks/Behaviors/Skills → conceder permissões · Observability → mutar o domínio · Agent → criar Agent ou Process.

---

## 59. Component Responsibility Matrix

**Owns** = único autorizado a mutar. **Reads** = consulta. **Emits** / **Consumes** = eventos (ou mensagens).

| Component | Owns | Reads | Emits | Consumes |
| --- | --- | --- | --- | --- |
| **Cortex API** | Casos de uso, validação de entrada | Domain via serviços | Erros estruturados | — |
| **Planner** | *Proposed* Task Graph | Contexto do projeto | `plan.proposed` | Objetivo |
| **Graph Validator** | Veredito de validade | Capabilities, Policy, Permission, limites | `plan.validated/rejected` | `plan.proposed` |
| **Orchestrator** | **Task Lifecycle**, avanço do grafo, aplicação do retry à Task | Task Graph, resultados de Execution, Router decisions | `task.*` | `execution.*`, `message.*` (delegate/spawn), `plan.validated` |
| **Task Graph** | DAG e dependências | Estado das Tasks | `task.ready/blocked` | `task.completed/failed/cancelled` |
| **Router** | `RoutingDecision` | Capability Registry, Policy, health, histórico | `routing.decision` | `runtime.health_changed`, `runtime.capabilities_changed` |
| **Scheduler** | Fila de Executions `QUEUED`, decisão de admissão | Tasks `READY`, Resource snapshot, Policy, Autonomy, Isolation Policy | `execution.queued/admitted`, `scheduler.decision` | `resource.available`, `task.ready`, `execution.*` |
| **Execution Manager** | **Execution Lifecycle**, vínculos Task↔Agent↔Session↔reserva↔workspace | Agent/Session state, reservas | `execution.*` | `process.*`, `session.*`, comandos do Scheduler/Supervisor |
| **Agent Manager** | **Agent Lifecycle**, **Session registry** | Definição de Agent, fatos do adapter | `agent.*`, `session.*` | `process.*`, `execution.*` (para BUSY/READY) |
| **Agent Supervisor** | Políticas de saúde, incidentes | Estados, Process snapshots, pressão de recursos | `execution.stalled`, `incident.*` | `process.*`, `session.*`, `execution.*`, `loop.*`, `resource.*` |
| **Process Manager** | **Process Lifecycle**, mapa process→owner, árvores | Resource probe, PID/start_time | `process.*` | Comandos (via adapter) |
| **Resource Manager** | Accounting, reservas por Execution, filas de admissão, limites | Métricas do Process Manager e do SO | `resource.*` | `process.*`, `execution.*` |
| **Runtime Adapter** | Tradução CLI↔contrato | CLI, Process Manager API | `RuntimeEvent` → `agent.output/message/tool_called/file_changed`, `runtime.health_changed` | Comandos `AgentRuntime` |
| **Capability Registry** | Capabilities declaradas/confirmadas | Adapters | `runtime.capabilities_changed` | `runtime.health_changed` |
| **Event Bus / Message Bus** | Transporte / mensagens e inbox-outbox | — / Policy, Permission | — / `message.*` | Todos / — |
| **Context Manager** | Itens e envelopes de contexto | Config, Skills, resultados de Tasks | `context.envelope_built` | `task.completed`, `message.*` |
| **Policy Engine** | Regras allow/deny/prefer | Config, escopos | `policy.decision` | — |
| **Permission System** | Permissões, approvals, audit log | Policy, Capability, risco | `permission.*` | Pedidos de ação, respostas de approval |
| **Autonomy Controller** | Modo, quotas, contadores de spawn | Policy, Resource | `autonomy.mode_changed`, `quota.exceeded` | `spawn.*`, `task.*`, `agent.*` |
| **File Ownership** | Locks, reservations | `file_scope`, `agent.file_changed` | `file.lock_*`, `file.conflict_detected` | `execution.*` |
| **Git Manager** | Worktrees (lease por Task) e operações Git | Repositório | `worktree.*` | `execution.*`, comandos |
| **Loop Detector** | Assinaturas e contadores de loop | Eventos de ação/arquivo/teste/erro | `loop.suspected/confirmed` | `agent.tool_called`, `agent.file_changed`, `execution.*` |
| **Persistence** | Domain State, Execution History, (Journal V2) | — | `persistence.*` (falhas) | Eventos selecionados |
| **Recovery** | Reconciliação | Persistence, SO, Git | `recovery.*`, `core.recovery_completed` | — |
| **Diagnostics** | Checks e resultados | Adapters, Git, SO, config | `diagnostics.completed` | — |
| **Observability** | Projeções (timeline, métricas) | Eventos, Journal, métricas | — | Todos os eventos relevantes |
| **Hooks / Behaviors / Skills** | Definições e execução controlada | Config | `hook.*`, `behavior.changed`, `skill.changed` | Eventos-gatilho |
| **UI / CLI / MCP** | Apresentação / parse | Cortex API | — | Streams da API |

**Uso:** antes de criar lógica nova, localize o *Owns*. Dois componentes com o mesmo *Owns* indicam bug de arquitetura. Cada máquina de estado tem **um único dono** (Orchestrator → Task; Execution Manager → Execution; Agent Manager → Agent e Session; Process Manager → Process).

---

## 60. Invariants

Invariantes são afirmações **verdadeiras em todo instante observável**. Violações são bugs, não "estados raros". Cada uma deve ter, quando aplicável, (a) verificação em código, (b) teste e (c) reconciliação no Recovery/Supervisor.

### 60.1 Agent, Session e Process

| # | Invariante |
| --- | --- |
| I-A1 | Um Agent não possui dois Processes principais ativos sem justificativa registrada (capability + política). |
| I-A2 | Um Process tem **exatamente um owner lógico** (Session). Process sem owner é órfão e candidato a cleanup. |
| I-A3 | Uma Session tem **no máximo um** Process principal. |
| I-A4 | Um Agent em `CREATED` ou `STOPPED` não tem Session nem Process ativos. |
| I-A5 | Um Agent em `STARTING/READY/BUSY/STOPPING` tem Session/Process correspondentes — ou está sendo reconciliado como `CRASHED`. |
| I-A6 | **Agent `BUSY` ⇔ `current_execution_id` preenchido** (`BUSY` não existe na V1.0, §54.1). |
| I-A7 | `agent_id` é único, estável e independente de `display_name`, Session e PID. |
| I-A8 | Todo Agent criado por spawning tem `parent_agent_id`/`spawn_depth = parent+1` (só se `ephemeral` ou criado por política). |
| I-A9 | Nenhum Agent possui estado `COMPLETED`: concluir é fato da Task/Execution; o Agent volta a `READY` ou é removido. |
| I-A10 | Permissões do filho ⊆ permissões do pai (salvo aprovação explícita registrada). |
| I-A11 | Toda mudança de estado de Agent/Task/Execution/Process/Session passa pela sua máquina de estados, pelo seu **único dono**, e gera evento. |
| I-A12 | PID nunca é identidade; qualquer ação sobre PID valida `start_time`, marker e owner. |

### 60.2 Task, Execution e grafo

| # | Invariante |
| --- | --- |
| I-T1 | Uma Task tem **muitas Executions históricas**; uma Execution pertence a **exatamente uma** Task. |
| I-T2 | **Task `RUNNING` ⇔ existe Execution não terminal** para ela. |
| I-T3 | Uma Execution tem **no máximo um Agent executor ativo** e **no máximo uma Session ativa**. |
| I-T4 | **Execution terminal é imutável**; cada tentativa nova é uma nova Execution. |
| I-T5 | **Retry cria nova Execution** (ou `resume` explícito com `resumed_from_execution_id`); nunca reabre uma terminal. |
| I-T6 | Nº de Executions de uma Task ≤ `max_retries + 1` sem decisão humana registrada. |
| I-T7 | O Task Graph é **acíclico**; só o Graph Validator aprova grafo, e só grafo aprovado é executado. |
| I-T8 | Uma Task não inicia enquanto alguma dependência não estiver `COMPLETED`. |
| I-T9 | `COMPLETED` exige resultado registrado (e review aprovado, se exigido). |
| I-T10 | Task `FAILED` definitiva bloqueia dependentes (nunca os deixa `READY`). |
| I-T11 | Uma Task nunca está simultaneamente `COMPLETED` e `RUNNING`. |
| I-T12 | Falha de Execution não falha a Task automaticamente: quem decide é o Orchestrator, pela `retry_policy`. |

### 60.3 Recursos

| # | Invariante |
| --- | --- |
| I-R1 | **Nenhum Process é iniciado sem reserva válida** do Resource Manager, **ligada a uma Execution** (V1.0: à Session interativa). |
| I-R2 | Nenhuma Execution é admitida com recursos bloqueados (limite atingido / pressão acima do limiar). |
| I-R3 | Toda reserva é liberada em sucesso, falha, cancelamento e crash; reservas têm owner e TTL. |
| I-R4 | Processes ativos ≤ `max_active_processes`; Executions `RUNNING` ≤ `max_concurrent_agents`; Tasks `RUNNING` ≤ `max_parallel_tasks`. |
| I-R5 | Métrica indisponível é **desconhecida**, nunca zero. |
| I-R6 | Agents cadastrados (ou `READY` sem Process) não consomem slots de Process. |
| I-R7 | Buffers (stdout, logs, filas de eventos) têm limite superior definido. |

### 60.4 Segurança e permissões

| # | Invariante |
| --- | --- |
| I-S1 | **Nenhuma ação sensível sem capability + permission apropriadas.** |
| I-S2 | A verificação de permissão ocorre **no Core**; UI/CLI/MCP não a contornam. |
| I-S3 | `git.force_push`, `deploy` e `filesystem.delete` irreversível nunca são implicitamente liberados por behavior, hook ou skill. |
| I-S4 | Hooks, behaviors e skills **não elevam privilégio**. |
| I-S5 | Toda decisão de permissão sensível gera registro de auditoria. |
| I-S6 | Segredos nunca aparecem em logs, eventos, mensagens, snapshots, journal ou commits sem redaction. |
| I-S7 | Spawning só ocorre após policy + resource + capability + permission, e **sempre via Task filha**. |
| I-S8 | Approval pendente sobrevive a restart e expira de forma definida. |
| I-S9 | Em dúvida: negar ou pedir aprovação (fail closed). |

### 60.5 Comunicação e eventos

| # | Invariante |
| --- | --- |
| I-C1 | Eventos importantes possuem correlation ID (e, quando causados, causation ID). |
| I-C2 | Agents não se comunicam diretamente: toda mensagem passa pelo Message Bus. |
| I-C3 | Mensagens têm remetente e destinatário válidos; rejeições são registradas. |
| I-C4 | Cadeias de resposta têm profundidade limitada. |
| I-C5 | Um subscriber com defeito nunca impede a entrega a outros nem derruba o publisher. |
| I-C6 | Eventos são fatos: não são recusáveis nem usados como RPC. |
| I-C7 | Replay **não** reexecuta efeitos colaterais; o estado correto vem do Domain State, não do replay. |

### 60.6 Isolamento e arquivos

| # | Invariante |
| --- | --- |
| I-F1 | No máximo um escritor por recurso bloqueado; leitura pode ser compartilhada. |
| I-F2 | Locks pertencem a uma Execution e são liberados quando ela termina ou seu Process morre. |
| I-F3 | Uma worktree em uso (lease ativo de Task) nunca é removida. |
| I-F4 | Trabalho não integrado em worktree nunca é descartado sem confirmação/preservação. |
| I-F5 | O workspace principal não é modificado por Executions que exigem isolamento `worktree`. |
| I-F6 | Cada worktree registrada tem path, branch, `task_id` e (enquanto ativa) `execution_id`. |

### 60.7 Persistência e recovery

| # | Invariante |
| --- | --- |
| I-P1 | Recovery não cria duplicatas (Agents, Executions, Processes, Tasks, worktrees, mensagens). |
| I-P2 | Recovery é idempotente. |
| I-P3 | Escrita de snapshots críticos é atômica. |
| I-P4 | Todo dado persistido carrega versão de schema; migrações são explícitas. |
| I-P5 | Estado volátil (PID, handle) nunca é verdade após restart sem validação. |
| I-P6 | Journal (V2) distingue intent de fato confirmado e nunca é a única fonte de estado. |
| I-P7 | Ao fim do Recovery nenhum Agent/Execution permanece ativo sem Process confirmado. |

### 60.8 Lifecycle do app

| # | Invariante |
| --- | --- |
| I-L1 | Todo Process externo tem lifecycle, owner e forma segura de encerramento conhecidos. |
| I-L2 | Ao fechar o Cortex nenhum Process filho permanece órfão (ou é registrado e tratado no próximo boot). |
| I-L3 | Uma única instância dona dos Agents/Processes de um diretório de dados. |
| I-L4 | Só se aceitam comandos de execução após o Recovery. |
| I-L5 | Falha de MCP, CLI, hook, skill ou adapter não impede o startup do Core. |

### 60.9 Roteamento e autonomia

| # | Invariante |
| --- | --- |
| I-N1 | Não se roteia para capability inexistente/não confirmada. |
| I-N2 | Toda decisão de routing registra candidatos, exclusões, seleção e fallback. |
| I-N3 | Fallback não forma loop entre runtimes. |
| I-N4 | Troca de modo de autonomia é visível e persistida. |
| I-N5 | Quotas valem em todos os modos, inclusive Autonomous. |
| I-N6 | Nenhum LLM decide sozinho sobre recursos, locks, permissões, retries ou estados. |

### 60.10 Como verificar

Em código (guardas nas fronteiras) · em teste (cenários que tentam violar) · em runtime (Supervisor faz reconciliação leve: Agents × Sessions × Processes, reservas × Executions, locks × owners) · no Recovery (violações viram correções registradas) · na revisão de sessão (seção 68).

---
## 61. Architectural Rules

Regras rígidas. Quebrar uma regra exige decisão explícita registrada (e geralmente indica que a abstração precisa evoluir, não que a regra deva ser ignorada).

### 61.1 Regras principais

1. **Core não conhece CLI específica.** Detalhes de Claude Code/Codex/OpenCode vivem em adapters.
2. **UI não gerencia processos diretamente.** Nem persistência, nem Git, nem adapters.
3. **Runtime adapters não gerenciam scheduler.** Nem policy global, nem resource decisions.
4. **Scheduler não executa subprocessos diretamente.** Ele decide; lifecycle → adapter → Process Manager executa.
5. **LLM não controla diretamente recursos do sistema.** Aconselha com saída validada.
6. **Agents não contornam o Permission System.** Nenhuma superfície (UI/CLI/MCP/hook) o contorna.
7. **Comunicação passa pelo Message Bus.** Agentes não falam diretamente.
8. **Estado importante passa pela State Machine.** Ninguém atribui estado diretamente.
9. **Mudanças importantes geram eventos** (com correlation ID).
10. **Recovery deve ser idempotente.**

### 61.2 Regras adicionais

11. **Um único dono por estado mutável** (seção 59). Outros componentes pedem via comando.
12. **Comandos e eventos são coisas diferentes.** Eventos não são RPC; comandos podem ser recusados.
13. **Operações destrutivas e caras são validadas antes** de iniciar.
14. **Idempotência por padrão** em start/stop/cancel/cleanup/recovery.
15. **Toda espera tem timeout; todo retry tem teto.** Nada de loops sem limite.
16. **Todo buffer, fila, log e histórico tem limite.**
17. **Falha de componente periférico não derruba o Core** (adapter, hook, MCP, subscriber).
18. **Erros são estruturados e preservam causa.** Nenhuma exceção engolida silenciosamente.
19. **Métrica ausente = desconhecido.**
20. **Segredos nunca são registrados;** redaction na borda (adapter, logger, snapshot).
21. **Skills, hooks e behaviors são dados/ações tipadas, não código arbitrário na UI, e não concedem privilégio.**
22. **Capability ≠ Permission;** ambos são necessários.
23. **Configuração explícita, validada na inicialização,** com defaults conservadores.
24. **Mudanças de contrato são versionadas;** sem breaking changes silenciosas.
25. **Tempo e IDs são injetados** (ClockPort/IdPort) para determinismo em teste.
26. **Windows é primeira classe:** nenhuma suposição POSIX em caminho crítico sem equivalente.
27. **Sem processos extras gratuitos:** não abrir subprocesso para algo resolvível no próprio processo.

---

## 62. Anti-patterns

Arquiteturas que **não devem ser usadas**, com razão e alternativa.

| Anti-pattern | Por que é ruim | Em vez disso |
| --- | --- | --- |
| **Um subprocesso por Agent, sem limite** | RAM/CPU/handles crescem linearmente; trava o desktop; órfãos | Agent existente ≠ Process; admission control; fila; liberação por ociosidade (12–13) |
| **Um LLM controlando tudo** | Não determinístico, caro, persuadível (prompt injection), difícil de auditar | Core determinístico; LLM como conselheiro validado (3.2) |
| **UI falando com CLIs** | Segundo caminho de negócio; estados divergem; impossível testar sem UI | UI → Cortex API → Core → Adapter |
| **Agents no mesmo workspace sem isolamento** | Sobrescritas e conflitos silenciosos | Isolation Policy: locks/worktrees/readonly (27–28) |
| **Contexto inteiro para todos** | Custo, ruído, vazamento, injeção | Context Manager por camadas e referências (21) |
| **Retry infinito / reabrir Execution** | Esconde bugs, queima recursos, repete efeitos destrutivos | `max_retries`, backoff, nova Execution por tentativa, loop detection (29, 45) |
| **Spawn ilimitado ou Agent criando Agent** | Crescimento exponencial; perda de controle | Pedido → Task filha; quotas; profundidade; orçamento herdado (25–26) |
| **Logs/stdout sem limite; segredos em snapshots** | Disco, privacidade, vazamento persistente | Ring buffers, rotação, redaction, referências (33, 48) |
| **Polling agressivo** | CPU, bateria, jank | Eventos e watchers; timers agrupados; backoff |
| **Confundir Task, Execution, Agent, Session e Process** | Estados contraditórios; retry que corrompe histórico; "agente concluído" | Entidades distintas com máquinas próprias (4, 9) |
| **Agent `COMPLETED` / flags soltas (`isRunning`, `isDone`)** | Combinações impossíveis | State machine explícita; concluir é fato da Task/Execution |
| **Scheduler, Router, Supervisor ou Adapter fazendo o trabalho do outro** | Duas fontes de verdade; Core inconsistente | Fronteiras da seção 5.6; um dono por estado |
| **Planner executando o plano sem validação** | LLM vira autoridade | Proposed → Graph Validator → Approved |
| **Eventos como RPC; event sourcing completo "por precaução"** | Acoplamento oculto; custo sem necessidade | Comandos para pedidos, eventos para fatos; Domain State como verdade (30) |
| **Singleton global mutável** | Races; testes frágeis | Dono único + comandos serializados + injeção |
| **PID como identidade; matar por nome** | Mata o processo errado | `process_id` + PID + `start_time` + marker; ownership |
| **Shell encadeado por conveniência** | Processos extras, injeção, quoting no Windows | Invocação direta |
| **Adapter com policy/scheduler; `if runtime == X` no Core** | Acoplamento; quebra extensibilidade | Adapters só traduzem; capabilities e contrato |
| **Mock no lugar do caminho real; fingir capability** | "Pronto" que não funciona | Integração real; `Unsupported` explícito |
| **Métrica ausente como 0** | Decisões e UI enganosas | `Unknown(reason)` |
| **Recovery que reinicia tudo; reconciliar só uma camada** | Tempestade de processos; efeitos duplicados | Reconciliar todas as camadas (31.3), escalonar, perguntar |
| **Permissão checada só na UI; behaviors com código arbitrário** | Bypass por CLI/MCP; escalada | Enforcement no Core; políticas tipadas |
| **Rewrite total; abstração sem consumidor** | Perda de funcionalidade e prazo; complexidade sem valor | Adaptar, extrair, migrar; abstrair quando houver consumidor |
| **Dependência circular; lock sem owner/TTL; worktree compartilhada sem lease** | Impossível testar; deadlock; perda de trabalho | Portas e eventos; locks com owner e TTL; worktree como lease da Task |

---

## 63. Development Strategy

Como agentes de código e engenheiros trabalham no Cortex.

### 63.1 Antes de implementar

1. **Ler a arquitetura:** seções relevantes do Plan (mapa 0.2) e invariantes/regras (60–62); **a Sessão N completa do `TODO.md`** e as anteriores.
2. **Inspecionar o repositório:** árvore, entrypoints, configuração, testes; localizar os componentes responsáveis (matriz 59) e os consumidores de contratos públicos.
3. **Verificar como a UI conversa com o Core** e onde o estado é persistido; não criar um segundo caminho.
4. **Definir o menor conjunto de arquivos** e a sequência (contratos/portas → domínio → infraestrutura → superfícies → testes).
5. **Se o Plan não bate com o código real:** não presumir; aplicar a precedência (64.2) e registrar a divergência.

### 63.2 Durante a implementação

Mudanças incrementais que mantêm o sistema compilando e testável · preservar contratos existentes (migrar consumidores se mudar) · evitar reescritas e reutilizar abstrações · integrar ao fluxo real · validações centralizadas (UI/CLI/MCP) · liberar recursos em sucesso e em erro · erros estruturados com causa · logs úteis sem segredos · **sem dependências por conveniência** (justificar) · **sem funcionalidades de sessões futuras** · Windows primeiro.

### 63.3 Depois de implementar

Testar (unidade dos contratos/estados, um caminho completo, entradas inválidas, uma falha de integração) · **executar a aplicação** (compilar não basta) · verificar regressões, invariantes (60), regras (61), órfãos e segredos · revisar o diff (sem código morto/debug) · atualizar a documentação técnica (e o Plan se a arquitetura mudou por decisão explícita) · registrar limitações reais · marcar a sessão no TODO só com os critérios atendidos.

### 63.4 Padrões de teste

| Nível | O que testar |
| --- | --- |
| **Domínio** | Quatro máquinas de estado (transições válidas e inválidas), task graph, Graph Validator, scheduler (ordem, fairness, starvation), router, políticas; `ClockPort`/`IdPort` falsos |
| **Contrato** | Suite comum de `AgentRuntime` para qualquer adapter |
| **Integração** | Process Manager com processo real; persistência com recovery; worktrees em repositório temporário |
| **Falha** | Matar processo, travar, estourar buffer, corromper snapshot, recovery após crash simulado (obrigatório na V2) |
| **Concorrência** | Start/stop simultâneos, reservas concorrentes, locks |
| **E2E** | Cenários da seção 53 (Sessão 25) |
| **Windows** | Caminhos com espaços, árvore de processos, encoding, bloqueio de arquivos |

Testes cobrem **comportamento**; retries não escondem testes instáveis. Falha causada pela sessão: corrigir antes de encerrar; pré-existente e fora de escopo: registrar sem virar reforma; ambiguidade: precedência (64.2), alternativa mais conservadora, decisão registrada.

---

## 64. Claude Code Operating Model

O Cortex será desenvolvido principalmente com agentes como Claude Code. Esta seção ensina o agente a trabalhar *dentro* do projeto.

### 64.1 Regras de conduta

Respeitar o `Plan.md` (arquitetura) e o `TODO.md` (escopo e ordem) · analisar o código antes de alterar · **não assumir que a arquitetura descrita já foi implementada** (o Plan é o destino) · verificar se o componente já existe com outro nome · não inventar módulos nem duplicar componentes (evoluir `ProcessManager`, não criar `ProcessService2`) · não criar features fora da sessão · preservar o que existe · não introduzir tecnologia sem justificar (0.4) · não contornar invariantes para "fazer passar" · pedir esclarecimento (ou registrar suposição) em conflito material e irreversível · não declarar pronto sem validar o fluxo real.

### 64.2 Ordem de precedência em conflitos

1. **Código existente e comportamento funcional são inspecionados primeiro.**
2. **O Plan define a arquitetura** (fronteiras, responsabilidades, invariantes, regras).
3. **O TODO define o escopo da sessão.**
4. **Decisões explícitas mais recentes prevalecem** (ADR, mensagem do usuário, commit claro).

| Conflito | Resolução |
| --- | --- |
| Código diverge do Plan, mas funciona e é usado | Não reescrever; convergir gradualmente **dentro do escopo**; registrar |
| Plan descreve componente que o TODO prevê em sessão posterior | Não implementar agora |
| TODO pede algo que viola uma invariante | Implementar a parte compatível; sinalizar; não violar |
| Divergência com decisão explícita mais recente | A decisão vence; atualizar o documento desatualizado |
| Plan e TODO divergem sem decisão | Plan vence em *como*; TODO vence em *o quê/quando* |

### 64.3 Protocolos de abertura e fechamento

```text
ABERTURA
[ ] Li a Sessão N do TODO (e dependências) e as seções do Plan dos componentes (57 + componentes)
[ ] Inspecionei árvore, entrypoints, configuração, testes; localizei módulos e consumidores
[ ] Sei o que já existe vs. o destino do Plan; defini arquivos e sequência
[ ] Identifiquei invariantes/regras que a sessão pode violar

FECHAMENTO
[ ] Fluxo principal funciona de ponta a ponta (execução real); testes e regressões verificados
[ ] Invariantes e regras relevantes verificadas; sem órfãos; sem segredos
[ ] Diff revisado; documentação e decisões registradas; limitações e migrações registradas
[ ] Critérios de aceitação atendidos; sessão marcada no TODO só agora
```

### 64.4 Relatório final e incertezas técnicas

O relatório é curto (o TODO é a fonte detalhada): o que mudou em arquitetura e comportamento, limitações reais, migrações/config e validações executadas. Sobre incertezas: **detalhes de CLIs externas** mudam, consulte o CLI instalado; **tecnologia não definida**: a opção mais simples que satisfaça os requisitos e que o repositório já use, com o trade-off registrado; **Windows**: testar no ambiente real; **números deste documento**: defaults configuráveis.

---

## 65. Definition of Done

### 65.1 Definition of Done geral (por sessão/componente)

Uma entrega **não está pronta** porque "o código compila". Está pronta quando **todos** os itens são verdadeiros: **integrada** ao caminho real (composition root, Cortex API, superfícies), não isolada sem consumidor · **funciona no fluxo real**, de ponta a ponta, com integração real quando disponível · **trata erros** (entradas inválidas, falhas de integração, timeouts, cancelamento) com erros estruturados e estado conhecido · **preserva** contratos e testes existentes, sem regressões (ex.: V1.0: criar Agent, iniciar runtime, ver saída, parar) · **respeita a arquitetura** (camadas, regras 61, invariantes 60, matriz 59) · **observável** (eventos nas transições, logs com correlation ID, sem segredos) · **testes adequados** (contratos, estados e transições, sucesso completo, entradas inválidas, ao menos uma falha de integração, concorrência em componentes críticos) · **respeita limites** (sem processos gratuitos, sem polling agressivo, buffers limitados) · **lifecycle limpo** (sem órfãos) · **persistência/recovery** quando a sessão exige · **segurança** (permissões no Core, sem bypass, sem segredos) · **Windows** verificado no ambiente real · **documentada** (decisões, config, migrações) · **escopo respeitado** (nada de sessões futuras) · **diff limpo**.

### 65.2 Itens adicionais por tipo de componente

| Tipo | Itens extras |
| --- | --- |
| **Runtime Adapter** | Suite de contrato; `health` não bloqueia; `Unsupported` explícito; sem órfãos; redaction; normalização de eventos/erros/exit |
| **State machines** (Agent, Task, Execution, Process) | Transições válidas e inválidas testadas; eventos emitidos; terminais estáveis; um único dono |
| **Scheduler/Supervisor/Orchestrator** | Fairness/starvation, retry limitado (nova Execution), timeout, cancelamento, liberação de reserva em falha |
| **Persistence/Recovery** | Crash simulado; idempotência; migração de schema; escrita atômica; matriz 31.3 |
| **Permission/Autonomy/Spawn** | Casos negativos (negado, expirado, quota); auditoria; bypass via CLI/MCP falha |
| **Isolation/Worktrees** | Órfãos recuperados; nunca remove em uso; conflito detectado; merge serializado |
| **UI** | Estados reais; botões desabilitados corretamente; sem métricas simuladas |
| **CLI/MCP** | Contratos estáveis; mesmos casos de uso; respeita permissões |
| **Docs/Landing** | Afirmações verificáveis; implementado × roadmap |

### 65.3 O que não conta como "pronto"

"Compila" · "passa só com mocks, nunca com o runtime real" · "funciona com o PATH do meu terminal" · "funciona porque os erros são ignorados" · "a UI mostra algo parecido com o estado" · "basta reiniciar o app".

---

## 66. Future Expansion

> **Aviso:** esta seção descreve **possibilidades futuras**. Nenhuma delas é escopo obrigatório da V1.0, V1.5 ou V2. O papel da seção é garantir que a arquitetura atual **não as impeça**.

| Possibilidade | Descrição | Por que a arquitetura atual não impede |
| --- | --- | --- |
| **Mais runtimes** | Gemini CLI, novos coding agents, runtimes baseados em API/SDK | `AgentRuntime` + capabilities + registry |
| **Cloud agents** | Agentes executando em ambiente remoto | `AgentRuntime` permite adapters que não criam processo local; Resource Manager trata concorrência lógica |
| **Remote execution** | Execução de tarefas em máquinas remotas | Portas (`ProcessPort`, `GitPort`), IDs estáveis, eventos |
| **Distributed workers** | Workers em várias máquinas coordenados pelo control plane | Scheduler/Resource Manager baseados em reservas e eventos; persistência via porta |
| **Plugins** | Extensões de terceiros (adapters, hooks, ações, checks) | Registries e contratos versionados |
| **Marketplace** | Distribuição de skills/plugins/policies | Skill registry com origem/versão/validação; modelo de confiança |
| **Analytics** | Métricas históricas de sucesso, tempo, custo (com telemetria confiável) | Journal e métricas; Router já registra histórico |
| **Team collaboration** | Vários usuários compartilhando projetos, aprovações, timeline | IDs estáveis, audit log, permissões por escopo (extensão para identidade de usuário) |
| **Políticas organizacionais** | Policies gerenciadas centralmente | Policy Engine com escopos e precedência |
| **Sandbox forte** | Isolamento de SO/contêiner para agentes | Process Manager/Adapter como pontos de injeção de sandbox; Permission System já modela as ações |
| **Replays/benchmarks** | Reexecutar cenários para comparar runtimes | Journal com correlation; RoutingDecision auditável |
| **Notificações externas** | Integração com chat/e-mail para approvals | Event Bus + Hooks |
| **Integração com issue trackers/CI** | Tarefas originadas de issues; resultados em PRs | Orchestrator + Hooks + adapters de integração |

**Regra:** nenhuma dessas possibilidades justifica adicionar complexidade agora. Preparar-se significa **manter limites limpos**, não construir antecipadamente.

---

## 67. Resultado final esperado

Como o Cortex se comporta **com a V2 completa**. Quem lê só esta seção deve visualizar o produto final.

### 67.1 Abertura e projeto

O usuário abre o Cortex; o Recovery reconcilia o estado anterior e uma faixa discreta informa "2 execuções foram interrompidas pelo fechamento anterior — revisar". O `doctor` roda em segundo plano: Git e dois runtimes (Claude Code e Codex) saudáveis; OpenCode não instalado (informativo). Ele aponta uma pasta Git em "Novo projeto": o Cortex valida o repositório e worktrees, aplica limites conservadores para o hardware detectado e o modo **Assisted**.

### 67.2 Objetivo, plano e validação

Objetivo: "Adicionar autenticação por token à API e cobrir com testes." O Planner (LLM opcional) **propõe** um grafo; o **Graph Validator** (determinístico) o valida (sem ciclos, capabilities satisfazíveis, limites); em Assisted o usuário vê e aprova o plano aprovado:

```text
Design do contrato de auth
 ├── Implementação do middleware
 ├── Migração/modelo de tokens
 └── Documentação da API
        ↓
Testes de integração → Review de segurança
```

### 67.3 Routing, agendamento e execução

Para cada Task `READY`, o Router filtra por capability, saúde e política (review de segurança vai para runtime **diferente** do autor; "OpenCode excluído: não instalado" aparece na timeline). O Scheduler cria **Executions** e só as admite quando o Resource Manager reserva recursos: com `max_concurrent_agents = 3`, as demais ficam `QUEUED` com motivo visível. A Isolation Policy escolhe isolamento suficiente: `worktree` para implementação com escopo incerto, `locks` para pastas disjuntas, `readonly` para review. Cada Execution roda num Agent, numa Session, sobre um Process; o Supervisor vigia e o Loop Detector observa. O dashboard mostra CPU/RAM (ou "indisponível", nunca "0%"), processos (3/4), Executions `RUNNING` (2/3) e a fila.

### 67.4 Comunicação, delegação, spawning e conflitos

O agente de middleware pede o formato do token (`request(context)`); o Message Bus entrega, a resposta é correlacionada. Ao precisar de um utilitário fora do escopo, **delega**: nasce uma Task filha, roteada e agendada. O agente de testes pede um auxiliar (spawn): resource → policy → capability → permission; o usuário aprova; nasce uma **Task filha** (profundidade 1, permissões ⊆ pai, cota consumida), executada por um Agent `ephemeral`, e o cleanup devolve o resultado. Dois agentes querem `config.py`: o File Ownership detecta; ou um espera o lock ou ambos usam worktrees e o conflito vira Task de integração.

### 67.5 Ação sensível e review

`git push` pede aprovação (risco alto) mostrando o que, para onde e por quem; `git push --force` e `deploy` exigem confirmação explícita sempre. Ao terminar a implementação, a Task vai a `REVIEWING`; o revisor (outro runtime) lê a worktree em `readonly` e emite veredito estruturado: `request_changes` abre nova Execution (limitada), `approve` libera o merge serializado e os testes pós-merge.

### 67.6 Cenário de ponta a ponta: falha, retry e recovery

Task `Implementar middleware` (`READY`):

| Passo | Task | Execution | Agent | Session | Process |
| --- | --- | --- | --- | --- | --- |
| Router escolhe `backend-01` (Claude Code); Scheduler cria #1 e a reserva é concedida | `RUNNING` | #1 `RUNNING` | `backend-01` `BUSY` | `ACTIVE` | `RUNNING` |
| Sem atividade: Supervisor interrompe e encerra a árvore | `RUNNING` | #1 `FAILED(stalled)` | `backend-01` → `READY` | `CLOSED` | `KILLED` |
| Orchestrator: falha retryable, tentativa 2 de 3 (a Task **não** falhou) | `READY` | #1 imutável | `READY` | — | — |
| Router devolve fallback `backend-02` (Codex); Scheduler cria #2 em worktree limpa | `RUNNING` | #2 `RUNNING` | `backend-02` `BUSY` | nova `ACTIVE` | novo `RUNNING` |
| **O usuário fecha a máquina.** No boot, Recovery: Process de #2 ausente (PID + `start_time` + marker) | `RUNNING` → `READY` | #2 `CRASHED(cortex_restart)` | `backend-02` `CRASHED` → `STOPPED` | `LOST` → `CLOSED` | ausente (`CRASHED`) |
| Reservas e locks liberados; worktree preservada; retry seguro, tentativa 3 de 3 | `READY` | #3 criada após confirmação | `backend-02` `READY` | nova | novo |
| #3 conclui; review aprovado | `COMPLETED` | #3 `COMPLETED` | `READY` | `CLOSED` | `EXITED` |

A timeline **da Task** mostra as três Executions, a decisão de fallback, o motivo do crash e a reconciliação. `backend-01` e `backend-02` continuam existindo como Agents; Sessions e Processes das Executions anteriores já não existem; nada foi duplicado.

### 67.7 Conclusão

Quando os nós terminais estão `COMPLETED`, o Cortex limpa worktrees integradas, libera recursos, remove Agents `ephemeral` e mostra um resumo: o que foi feito, por quem (runtime/modelo), quanto tempo, quantas Executions por Task, decisões de routing/permissão/spawning, arquivos alterados e a timeline completa. Não restam processos órfãos; a máquina volta ao repouso.

### 67.8 Propriedades que o usuário percebe

**Controle** (sabe o que roda, espera, falhou ou precisa dele) · **Segurança** (nada perigoso sem autorização) · **Previsibilidade** (mesmas regras, mesmo comportamento) · **Leveza** (mais Agents cadastrados ≠ mais Processes) · **Resiliência** (falhas contidas e recuperáveis) · **Explicabilidade** (toda decisão tem registro e motivo) · **Extensibilidade** (novos runtimes entram sem reescrever o sistema).

---

## 68. Checklist arquitetural final

Auditoria periódica e Sessão 25. Cada item é **verificado no código e no comportamento**, não por convicção.

**Core e modelo**
- [ ] Camadas Presentation/Application/Domain/Infrastructure, dependências na direção correta; um composition root; startup → recovery → ready → drain → stop.
- [ ] Portas definidas (Process, Runtime, Storage, Git, Clock, Id, ResourceProbe, Log, Filesystem); Core não referencia CLIs específicas.
- [ ] Agent, Task, Execution, Session e Process são entidades distintas, cada uma com **um único dono** e uma máquina de estados própria (seção 9); transições inválidas rejeitadas.
- [ ] Nenhum Agent em `COMPLETED`; "efêmero" é política de ciclo de vida.
- [ ] Retry cria nova Execution; Execution terminal é imutável; `Task RUNNING ⇔ Execution não terminal`.
- [ ] Planner propõe, Graph Validator valida, só grafo aprovado é executado; fronteiras Planner/Orchestrator/Router/Scheduler/Supervisor/ProcessManager/ResourceManager respeitadas (5.6).

**Processos, recursos e execução**
- [ ] Process Manager é o único criador de processos; owner, PID + `start_time` + marker, árvore encerrada em duas fases.
- [ ] Nenhum Process sem reserva ligada a uma Execution; reservas liberadas em todos os caminhos; métrica ausente = desconhecida.
- [ ] Agents cadastrados não consomem slots; limites de processos, Executions e Tasks aplicados.
- [ ] Supervisor classifica falhas; Orchestrator decide o destino da Task; timeouts e tetos de retry em tudo.

**Eventos, comunicação e contexto**
- [ ] Event Bus por fase (V1.5 simples; V2 com journal, replay, backpressure, coalescing, retenção, versionamento); subscribers isolados; correlation/causation IDs.
- [ ] Message Bus com limites; Agents não se falam diretamente; contexto por referência e camadas, registrado na Execution.

**Roteamento, segurança e autonomia**
- [ ] Router não roteia para capability inexistente; decisão registrada; fallback sem loop.
- [ ] Capability ≠ Permission; checagem no Core; ações irreversíveis nunca implícitas; fail closed; auditoria; sem segredos em logs.
- [ ] Spawning sempre via Task filha, com quotas, profundidade, herança de permissões e cleanup; modos de autonomia respeitam quotas.

**Isolamento, persistência e recovery**
- [ ] Isolation Policy (shared/locks/worktree/readonly) escolhe o suficiente; worktree como lease da Task; nunca removida em uso.
- [ ] Domain State, Execution History e Event Journal separados; escrita atômica; versão de schema; sem event sourcing completo.
- [ ] Recovery idempotente, na ordem Process → Session → Agent → Execution → Task → Resources → Worktrees/Locks; sem duplicatas; nenhuma Execution ativa sem Process.

**Observabilidade, superfícies e extensões**
- [ ] Timeline centrada na Task; dashboard centrado em Execution; UI só mostra estados que o Core conhece; nenhuma métrica simulada.
- [ ] UI/CLI/MCP usam os mesmos casos de uso; MCP/CLI sob o mesmo enforcement.
- [ ] Skills, hooks e behaviors tipados, sem elevar privilégio nem recursão; falha de periféricos não derruba o Core.

**Plataforma e processo**
- [ ] Windows primeira classe; encerramento limpo sem órfãos; instância única.
- [ ] V1.0 pequena (Project, Agent, Runtime, Session, Process, UI, persistência e lifecycle básicos); V1.5 e V2 evoluem sem criar segundo mecanismo.
- [ ] Invariantes da seção 60 verificadas em código, teste, Supervisor e Recovery; Definition of Done (seção 65) cumprida por sessão.

---

## 69. Apêndice — Glossário definitivo

### 69.1 Entidades

| Termo | Definição (única) | Não confundir com |
| --- | --- | --- |
| **Project** | Escopo de trabalho: repositório, configuração, limites, Agents, Tasks | — |
| **Agent** | Ator **persistente** (ou efêmero por política): identidade, runtime, configuração, permissões; ciclo próprio | Task, Process |
| **Task** | **O que** deve ser feito: objetivo, dependências, critérios, política de retry | Execution (a tentativa), Process |
| **Execution** | **Uma tentativa** de uma Task, por um Agent, numa Session, com reserva e workspace; imutável ao terminar | Task, Process |
| **Runtime Session** | Vínculo de conversa/uso de um Agent com um runtime, com contexto e histórico; **definição única** em 4.1 | Process, Execution |
| **Process** | Processo do SO (e sua árvore) controlado pelo Process Manager | Agent, Session |
| **Runtime** | Tipo de CLI integrada (Claude Code, Codex…) | Adapter |
| **Runtime Adapter** | Tradutor entre o contrato `AgentRuntime` e uma CLI | Runtime |
| **Task Graph** | DAG de Tasks; *Proposed* (Planner) ou *Approved* (Graph Validator) | — |
| **Worktree** | Diretório Git isolado; *lease* de Task | Workspace principal |

### 69.2 Componentes

| Termo | Definição curta |
| --- | --- |
| **Planner** | Define **o quê**: propõe grafo (LLM só aconselha) |
| **Graph Validator** | Valida o grafo proposto, de forma determinística |
| **Orchestrator** | Coordena Tasks e o grafo; dono do ciclo da Task e do retry |
| **Router** | Decide **quem** (runtime/Agent) |
| **Scheduler** | Decide **quando** (Executions, fila, admissão) |
| **Execution Manager** | Dono do ciclo da Execution e de seus vínculos |
| **Agent Manager** | Dono do ciclo do Agent e do registro de Sessions |
| **Supervisor** | Pergunta "está rodando corretamente?"; classifica falhas |
| **Process Manager** | Controla **como** o processo roda (criar, parar, árvore) |
| **Resource Manager** | Responde "há recursos?"; admissão e reservas por Execution |
| **Recovery** | Reconcilia o estado persistido com o mundo real no boot |

### 69.3 Conceitos

| Termo | Definição curta |
| --- | --- |
| **Control plane** | Decide, limita, observa e recupera; separado de quem executa |
| **Admission control** | Aceitar, enfileirar ou recusar uma Execution por recursos e política |
| **Capability** / **Permission** / **Policy** | O que consegue / o que é permitido / regras allow-deny-prefer |
| **Isolation Policy** | `shared`, `locks`, `worktree` ou `readonly`: o isolamento **suficiente** |
| **Reservation** | Recurso reservado a uma Execution; liberado em todos os caminhos |
| **Correlation ID / Causation ID** | Liga eventos de uma operação / aponta o que causou o evento |
| **Envelope** | Pacote de contexto de uma Execution, com proveniência |
| **Spawn** | Pedido de um Agent para criar trabalho/ajuda; o Cortex cria uma **Task filha** |
| **Domain State / Execution History / Event Journal** | Estado atual / histórico imutável de tentativas / log de eventos (V2) |
| **Incident** | Ocorrência operacional que merece atenção (crash loop, stall, órfãos, pressão) |
| **Stalled** | Process vivo sem progresso |
| **Fail closed** | Em dúvida, negar ou pedir aprovação |
| **Idempotente** | Repetir não altera o resultado além da primeira vez |

### 69.4 Mapeamento de termos antigos e sinônimos

| Termo | Uso correto |
| --- | --- |
| **run**, **attempt**, **tentativa** | = **Execution** |
| **retry** | Nova Execution da mesma Task (ou `resume` explícito com `resumed_from_execution_id`) |
| **resume** | Nova Execution que retoma uma Session/contexto anterior |
| **session** | Sempre **Runtime Session**; nunca um Process, nunca "sessão do TODO" (que é **sessão de desenvolvimento**) |
| **agente ocioso** | Agent `READY` (antes `IDLE`) |
| **agente trabalhando** | Agent `BUSY` (antes `WORKING`) |
| **agente concluído** | Inexistente: concluir é fato da Task/Execution |
| **processo/instância do agente** | Process do Agent (via Session) |
| **tarefa em revisão** | Task `REVIEWING` (antes `WAITING_REVIEW`) |

---

*Fim do `Plan.md`. Este documento e o `TODO.md` formam o contrato principal de desenvolvimento do Cortex: o Plan define a arquitetura; o TODO define o trabalho.*

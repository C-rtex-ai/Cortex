# Cortex — Plano de produto e arquitetura

> **Papel deste documento.** Estratégia, estado verificado, invariantes, estágios e decisões. O `TODO.md` contém o trabalho atual. Não repetir aqui o que está no código ou nos testes, e não repetir no TODO o que está aqui.
> **Idioma:** português. Identificadores (estados, eventos, campos, comandos) permanecem em inglês.
> **Data da revisão:** 2026-10-18. Base: leitura do repositório (HEAD `67a930a` e árvore de trabalho), `docs/QA_REPORT.md` (2026-10-17) e pesquisa de concorrência do mesmo dia.

## 0. Como usar

- Por tarefa, leia o estágio correspondente em §5, as invariantes citadas em §3 e os módulos tocados. Não leia o documento inteiro.
- O código prevalece sobre este documento. O estado aqui descrito vale na data indicada; confirme antes de afirmar algo sobre ele.
- Vocabulário de status: **Verificado** (há teste ou roteiro reproduzível que passou), **Implementado** (existe, sem verificação suficiente), **Parcial**, **Planejado**, **Candidato** (sem evidência de necessidade), **Defeito** (aberto, com severidade).
- Em conflito, vale a ordem: código funcional existente → este Plan (fronteiras e invariantes) → TODO (escopo atual) → decisão explícita mais recente (ADR ou mensagem do usuário).

## 1. Tese do produto

**O Cortex ajuda desenvolvedores a controlar e coordenar trabalho de agentes de código com confiabilidade: execução real, estado verdadeiro, recuperação previsível e verificação do resultado.** Não é um agregador de terminais. Uma interface unificada, sozinha, não diferencia o produto.

Hipóteses a validar (nenhuma está validada):

- **H1 (problema):** desenvolvedores Windows que usam mais de um agente perdem tempo e trabalho por falta de controle sobre processos, estado e resultados.
- **H2 (solução):** um Core que controla processos, persiste estado e recupera após falhas reduz intervenções manuais em tarefas reais, comparado ao fluxo atual.
- **H3 (verificação):** conclusão baseada em evidência (teste, comando, diff) é percebida como confiável e vale o custo de configuração.

**Evidência de demanda em 2026-10-18:** 1 participante verificado no beta (aberto em 2026-10-14, 15 vagas). Não há dados de uso recorrente nem de disposição a pagar. Não afirmar product-market fit.

### 1.1 Concorrência (pesquisa de 2026-10-18, fontes oficiais)

| Produto | Plataforma | Relevância para o Cortex |
| --- | --- | --- |
| Claude Code desktop | macOS, Windows, Linux (beta) | Sessões paralelas, worktrees e subagentes; cobre o caso básico no Windows |
| Claude Code agent teams | Terminal; experimental, desligado por padrão | Coordenação entre instâncias com lista de tarefas compartilhada |
| Codex app (OpenAI) | macOS; Windows desde março de 2026 | Threads paralelas e worktrees nativos |
| Conductor | macOS, iOS, API | Sandboxes em nuvem; Windows não citado |
| Superset | macOS; Linux experimental; sem Windows | Mais próximo em funcionalidade; a ausência de Windows é a única lacuna de plataforma identificada |
| Vibe Kanban | Apache-2.0 | Em descontinuação, segundo o próprio README |

**Consequência:** sessões paralelas não diferenciam o Cortex. A diferenciação precisa vir de recuperação, verificação ou coordenação, e nenhuma delas está demonstrada. A vantagem de plataforma (Windows nativo, com Job Objects e ConPTY) só importa se a confiabilidade for demonstrada.

## 2. Estado atual

> Linhas atualizadas em 2026-12-18 onde há evidência fechada posterior à revisão de 2026-10-18 (WP-01, WP-02, WP-03, catálogo MCP, workflows); o restante segue valendo na data da revisão.

| Capacidade | Status | Evidência e observações |
| --- | --- | --- |
| Projetos e Agents persistidos em JSON, com escrita atômica e `schema_version` | Verificado | Testes de infraestrutura; QA: remoção de agente sobrevive a reinício |
| Máquina de estados do Agent, com dono único e transições inválidas testadas | Verificado | Testes de domínio |
| Encerramento gracioso: drain, `mcp.stopped`, filho encerrado | Verificado | QA 2026-10-17, com agente `READY` e sem agente |
| Claude Code: início até `READY` | Verificado | QA: handshake em app real, sem turno de modelo |
| Claude Code: turno real com modelo | **Não verificado** | Nenhum turno real registrado |
| Codex e OpenCode | Implementado | Testes de contrato; testes contra CLI real marcados `#[ignore]` e não executados; criação só via MCP |
| Objective → Tasks com tentativas, dependências e validação de grafo | Implementado | ADR 0011; testes de orquestração com runtime de teste |
| Conclusão de Task = fim de turno com sucesso do agente | **Lacuna** | Nenhuma verificação independente do resultado (ver Stage B) |
| Recuperação no boot: Agents ativos → `CRASHED`; Tasks `RUNNING` → política de retry; processos órfãos encerrados por identidade | Verificado | WP-01 (2026-10-18, Planning/TODO.md): harness kill_recovery, 20 de 20 mortes abruptas em pontos definidos com estado consistente e zero órfãos; roteiro do Plan §7 no app real, 22 de 22 |
| Sessões e saída de agentes em memória; não são retomadas após reinício | Por desenho (V1.0) | README: agentes voltam `STOPPED` (fechamento normal) ou `CRASHED` (abrupto) |
| Fechamento com janela já fechada e processo ativo (F-02) | Resolvido, com contenção residual | WP-02 (2026-10-18): causa identificada (janela WebView2 que nunca existiu), correção e aceite 10 de 10; recorrência em 2026-10-22 sem reprodução (5 de 7) contida por guarda de 10 s (window.close_stalled) — causa do Destroyed ausente segue desconhecida (Planning/TODO.md, WP-02) |
| MCP local em `127.0.0.1`, com token e proteção contra DNS rebinding | Implementado | Smoke test do QA: 8 de 8 |
| MCP remoto por OAuth, via túnel HTTPS do usuário | Implementado, **não auditado** | ADR 0010 |
| Ferramentas MCP | Verificado | 32 ferramentas; catálogo conferido pelo teste reference_docs; README e docs/reference.md dizem 32 |
| Skills globais, hooks e behaviors | Implementado | ADRs 0014 e 0016; utilidade para o usuário não demonstrada |
| Painéis listados como inertes no README | **A confirmar** | Commit `f6076cf` adiciona telas de Hooks e Behaviours; README não foi atualizado |
| Instalador 0.2.0 | Implementado, sem assinatura de código | README; `docs/releases.md` |
| `unsafe` em processos, PTY e órfãos | Auditado | WP-03 (2026-10-18/19): 44 blocos em produção, todos com // SAFETY:; clippy com 0 undocumented_unsafe_blocks (Planning/TODO.md, WP-03) |
| `unwrap`/`expect` em caminho de produção | Auditado | WP-03: a contagem de ~670 estava errada (incluía arquivos de teste); medição por clippy: 0 unwrap e 22 expect, 19 deles fora do escopo do WP-03 e não triados um a um (Planning/TODO.md, WP-03) |
| Testes | Verificado (QA) | Na revisão de 2026-10-17: 790 testes Rust e 409 de UI passando; não reexecutados nesta revisão |
| Integração contínua | Confirmado, parcial | Dois workflows: dependency-audit.yml (push na main, PR, semanal e manual; cargo audit + npm audit) e windows-installer.yml (release). Nenhum roda fmt, clippy ou test em push ou PR |
| Comunicação entre agentes, routing, CLI | Planejado | Sem implementação (ver §5.1) |
| Árvore de trabalho | **Atenção** | Muitas alterações não commitadas fora de `Planning/` (landing, commercial, skills, documentos de produção, áudios) |

### 2.1 Decisões de arquitetura que continuam válidas

ADRs em `docs/adr/` registram as decisões. Os mais relevantes hoje: 0002 (Agents, projetos e event bus), 0003 (Claude Code como primeiro runtime), 0005 (controle básico), 0006 (terminal interativo), 0008 (MCP), 0009 (runtime adapters), 0010 (MCP remoto por OAuth), 0011 (orquestração básica: Objective, Task com tentativas, Agent `BUSY`), 0014 (skills globais) e 0016 (hooks e behaviors). O ADR 0004 ("Sem Remove") foi superado pelo F-01 (ver D-04).

## 3. Invariantes

Cada invariante deve ter, quando aplicável, verificação em código, teste e reconciliação no recovery. Violação é defeito, não estado raro.

**Entidades e estados**
- **I1.** Cinco entidades, nunca misturadas: **Agent** (executor), **Task** (o quê), **Execution** (uma tentativa), **Runtime Session** (vínculo de conversa com o runtime), **Process** (processo do SO).
- **I2.** Agent não tem `COMPLETED`. Estados: `CREATED, STARTING, READY, BUSY, STOPPING, STOPPED, FAILED, CRASHED, BLOCKED`. `BUSY` ⇔ `current_execution_id` preenchido.
- **I3.** Cada máquina de estados tem um único dono. Toda transição passa por ele, gera evento, e transição inválida é erro de domínio testado.
- **I4.** Execution terminal é imutável. Retry cria nova Execution, ou `resume` explícito com `resumed_from_execution_id`.
- **I5.** Task `RUNNING` ⇔ existe Execution não terminal; a verificação de conclusão faz parte da Execution. Task não inicia antes de suas dependências estarem `COMPLETED`. `COMPLETED` exige resultado registrado e evidência registrada: a verificação configurada do projeto passou (comando, código de saída e saída redigida gravados na Execution) ou um humano aprovou explicitamente. O fim de turno sozinho não conclui. Tasks concluídas antes do `schema_version 2` de `objectives.json` ficam como estão, marcadas sem evidência. Task `BLOCKED` não tem Execution não terminal e só sai por ação humana (aprovar, tentar de novo, cancelar). O grafo é acíclico e validado antes de executar. (ADR 0020; implementação no WP-07.)
- **I6.** Falha de Execution não falha a Task automaticamente. Quem decide é o Orchestrator, pela política de retry, com teto.

**Processos e recuperação**
- **I7.** Todo processo tem owner (Session) e forma de encerramento conhecidas. Filho não sobrevive ao Cortex sem registro e tratamento no próximo boot.
- **I8.** PID não é identidade. Toda ação sobre processo valida PID, `start_time` e marcador de owner. Nunca por nome de executável.
- **I9.** Estado volátil (PID, handle) não é verdade após reinício sem validação. Ao fim do recovery, nenhum Agent ou Execution ativo fica sem Process confirmado.
- **I10.** Recovery é idempotente, não duplica entidades, roda só com o Core em `STARTING`, e comandos de execução só são aceitos depois dele.
- **I11.** Escrita de estado crítico é atômica. Todo dado persistido carrega `schema_version`. Migrações são explícitas.
- **I12.** Falha de MCP, CLI, hook, skill ou adapter não impede o startup do Core.
- **I13.** Uma única instância é dona dos Agents e Processes de um diretório de dados.

**Recursos e buffers**
- **I14.** Nenhum processo é iniciado sem reserva válida do Resource Manager. Reservas têm dono e são liberadas em sucesso, falha, cancelamento e crash.
- **I15.** Métrica indisponível é "desconhecida", nunca zero. Buffers de saída, logs e filas têm limite.

**Segurança**
- **I16.** A decisão de permissão fica no Core. UI, CLI e MCP não a contornam.
- **I17.** Fail closed. Ação irreversível (`git.force_push`, `deploy`, exclusão irreversível) exige confirmação humana e nunca é liberada implicitamente por hook, skill ou behavior.
- **I18.** Hooks, skills e behaviors não elevam privilégio. Permissões de filho são subconjunto das do pai.
- **I19.** Segredos não aparecem em logs, eventos, snapshots ou commits sem redação. Variáveis de ambiente de filhos vêm de allow-list.
- **I20.** Saída de agente, conteúdo de arquivo e argumentos MCP são dados não confiáveis. Nunca viram comando sem validação e permissão.
- **I21.** Toda decisão sensível de permissão gera registro de auditoria.

**Eventos e comunicação**
- **I22.** Eventos importantes têm `correlation_id`. Eventos são fatos, não comandos nem RPC.
- **I23.** Um subscriber com defeito não impede a entrega a outros nem derruba o publisher.
- **I24.** Agentes não se comunicam fora do Message Bus. Vale quando a comunicação entre agentes existir.

## 4. Arquitetura

| Camada | Crate | Responsabilidade |
| --- | --- | --- |
| Domínio | `cortex-domain` | Entidades, máquinas de estado, erros, portas |
| Aplicação | `cortex-application` | API do Cortex: ponto único de entrada de todas as superfícies |
| Infraestrutura | `cortex-infrastructure` | Configuração, dados, lock de instância, logs, processos, PTY, persistência |
| Runtimes | `cortex-runtime-claude-code`, `-codex`, `-opencode` | Tradução de cada CLI. Só eles conhecem a CLI |
| MCP | `cortex-mcp` | Superfície MCP (Streamable HTTP; OAuth 2.1 para acesso remoto) |
| Composição | `cortex-bootstrap` | Monta o Core; startup, recovery, drain e stop |
| Desktop | `apps/desktop` (Tauri 2 + React) | A UI fala com o Core só por IPC |

Regras: dependências apontam para o domínio; o Core não conhece CLI específica; adapters traduzem e não decidem; persistência só por repositórios; tempo e IDs são injetados. `crates/cortex-bootstrap/tests/architecture.rs` verifica as camadas.

### 4.1 Runtime de referência

**Claude Code é o runtime de referência (D-01).** Evidências: é o único que a UI cria; é o único com handshake verificado em app real; os três adapters têm cobertura unitária comparável (47 a 48 testes cada), então a diferença não está na cobertura de contrato. Codex e OpenCode entram somente no Stage D.

O contrato é `AgentRuntime`, com capabilities declaradas (`interactive_input`, `interrupt`, `streaming`, `turn_completion`). O Core só despacha para um runtime que declara o que a tarefa exige. Capacidade não declarada é `Unsupported` explícito, nunca simulada.

### 4.2 Estados (resumo; a definição vive no código)

- **Task:** a implementação atual segue o ADR 0011 (`CREATED, READY, RUNNING, COMPLETED, FAILED, CANCELLED`). O ADR 0020 (aceito; implementação no WP-07) acrescenta `BLOCKED`: não terminal, sem Execution, com a causa registrada, e só sai por ação humana (`READY`, `COMPLETED` com aprovação, `CANCELLED`). `RUNNING` passa a incluir a verificação de conclusão. O status derivado do Objective ganha `BLOCKED` e nunca é `COMPLETED` com Task não concluída. `WAITING` e `REVIEWING` continuam planejados.
- **Execution:** ainda não é entidade própria. Hoje a tentativa é um registro dentro da Task (`attempts[]`). O Execution Manager é candidato (§5.1, S19).
- **Process:** `CREATED, STARTING, RUNNING, STOPPING, EXITED, CRASHED, KILLED, LOST`. `LOST` é resolvido pelo recovery para um estado final.

### 4.3 Recuperação no boot (contrato)

Ordem: (1) validar o estado persistido (versão e integridade) e migrar `objectives.json` da versão 1 para a 2, com cópia de segurança (ADR 0020); (2) Process → Session → Agent: um processo registrado como ativo só é mantido se PID, `start_time` e marcador do Cortex confirmarem a identidade; caso contrário, Process vai a estado final, Session é `LOST` e Agent vai a `CRASHED`; (3) Execution não terminal sem processo confirmado vai a `CRASHED(cortex_restart | process_lost)`; (4) Task `RUNNING` sem Execution viva vai a `READY` (retry seguro) ou `BLOCKED` (retry potencialmente destrutivo ou sem política); (5) reservas e locks órfãos são liberados; (6) processo com marcador do Cortex sem dono válido é encerrado após validar identidade (`process.orphan_detected`); (7) emite `core.recovery_completed`.

Uma Execution em verificação é uma Execution não terminal: sem processo confirmado, vai a `CRASHED(cortex_restart)` e nunca a `COMPLETED`. Task `BLOCKED` não é tocada pelo recovery (ADR 0020).

**Implementado na V1.0:** agentes ativos viram `CRASHED`; tarefas `RUNNING` passam pela política de retry; processos órfãos são encerrados por identidade; registros de processo sem processo real são descartados. **Não existe reanexação** na V1.0, porque sessões não sobrevivem ao reinício.

| Divergência entre camadas | Ação do recovery |
| --- | --- |
| Process registrado e inexistente | Process `CRASHED`; Execution `CRASHED`; Task `READY` ou `BLOCKED` |
| PID existe, mas pertence a outro programa (`start_time` diferente) | Não tocar no processo; tratar como inexistente |
| Process confirmado sobreviveu ao reinício | Encerrar de forma controlada e registrar `CRASHED(cortex_restart)`. Reanexar só se o runtime declarar suporte |
| Task `RUNNING` sem nenhuma Execution viva | Task `READY` (nova Execution) |
| Reserva sem processo | Execution `CANCELLED`; liberar reserva |
| Execution terminal com Session ou Process ainda ativos | Encerrar Session e Process; registrar |
| Worktree registrada e ausente | Execution `CRASHED(workspace_lost)`; Task `BLOCKED` |
| Lock sem dono vivo | Liberar |
| Agent `BUSY` sem `current_execution_id` | Agent `READY`, ou `CRASHED` se não houver Session |
| Execution em verificação, com processo de verificação registrado | Processo encerrado por identidade; Execution `CRASHED(cortex_restart)`, verificação `INTERRUPTED`; Task `READY` ou `FAILED` pela política (ADR 0020) |

**Regra de ouro:** a realidade vence o registro, e o recovery só encerra o que consegue provar que pertence ao Cortex.

## 5. Estágios

Os estágios são progressivos. Um estágio começa quando o anterior tem sua saída cumprida. Trabalho de validação pode começar durante o estágio anterior.

### Stage A — Execução confiável e estado verdadeiro (em andamento)

**Objetivo:** o que o Cortex afirma sobre processos, tarefas e recuperação é verdadeiro, inclusive após falhas.

**Saída:**
1. Recuperação verificada com término abrupto de processo real, não só em teste unitário.
2. F-02 resolvido, ou causa identificada e coberta por teste.
3. Caminhos de execução (processo, PTY, órfãos, recovery, persistência) sem `unwrap`/`expect` capazes de derrubar o Core. Cada `unsafe` documenta seu invariante.
4. Linha de base reproduzível: suíte completa e roteiro de regressão executados e registrados.
5. Árvore de trabalho e documentação alinhadas com o código.

### Stage B — Um fluxo excelente com Claude Code

**Objetivo:** o fluxo de ponta a ponta funciona, é previsível e é mais confiável que o método manual do usuário.

**Fluxo:** criar projeto → criar agente Claude Code → enviar objetivo com 1 a 3 tarefas → acompanhar saída e estado reais → concluir com **verificação por evidência** (comando de checagem configurado pelo projeto, como testes, ou diff revisado) → tratar falha, cancelamento e reinício.

**Regra nova:** conclusão de tarefa não depende só da declaração do agente. Isso altera I5 (D-02).

**Saída:** dez execuções reais em repositório de teste, com resultado, custo, tempo e intervenções manuais registrados. O critério de sucesso é fixado antes da execução, a partir da linha de base do WP-06.

### Stage C — Validação com desenvolvedores reais

**Objetivo:** decidir com dados se o produto merece continuar.

**Medidas:** tarefas concluídas com verificação aprovada; intervenções manuais por tarefa; dias de uso recorrente por semana; disposição a pagar medida por compromisso (pagamento ou pré-venda reembolsável), não por cliques nem inscrições.

**Saída:** decisão registrada (§6): continuar para o Stage D, reduzir escopo, pivotar ou parar. Limiares e método ficam no WP-09.

### Stage D — Segundo runtime

**Gate:** Stage B concluído e Stage C com decisão de continuar.

**Escolha:** Codex ou OpenCode, por dados de uso, em ADR próprio.

**Regras:** reutilizar o contrato `AgentRuntime`; testar diferenças de comportamento, sem supor equivalência; sem segundo modelo de estado; sem ramificações por CLI espalhadas pelo Core.

### Stage E — Orquestração, somente com evidência

**Candidatos:** dependências com paralelismo sob limites de recursos; isolamento por worktree e locks; comunicação entre agentes; visão tipo Kanban.

**Gatilho:** cada candidato entra quando um problema medido em Stage B ou C o exigir.

**Regra:** um único modelo de Task e Execution. Visões diferentes sobre o mesmo estado, nunca sistemas paralelos.

### Stage F — Plataforma, somente com dependência e valor demonstrados

**Candidatos:** CLI, routing, spawning, controlador de autonomia, observabilidade e timeline, expansão de skills, hooks e behaviors, MCP avançado, execução remota, marketplace.

Nenhum é obrigação. Cada um entra por dependência real e por valor demonstrado.

### 5.1 Histórico de sessões → classificação atual

O roadmap antigo era uma sequência de sessões (S1–S25). Esta tabela preserva o rastreio sem mantê-lo como sequência obrigatória.

| Sessão original | Situação | Destino |
| --- | --- | --- |
| S1–S8, S5.1, S10, S11 | Concluídas | Preservadas (ADRs citados em §2.1) |
| S9 Comunicação entre agentes | Não iniciada | Stage E |
| S12 Routing | Não iniciada | Stage F |
| S13 CLI | Não iniciada | Stage F (antecipar se a automação virar gargalo no Stage C) |
| S14 Documentação e instalação | Parcial (site de docs, instalador 0.2.0) | Stage A (alinhamento) e Stage C |
| S15 Landing | Parcial (landing existe; beta ativo) | Stage C; manter só o necessário para captar testadores |
| S16 Core de processos, recursos, estados e eventos | Parcial (Process Manager e Resource Manager básicos) | Stage A (lacunas) |
| S17 Persistência e recovery | Parcial (recovery de boot e `objectives.json` existem) | Stage A (WP-01) |
| S18 Adapters v2 e session binding | Não iniciada | Stage D |
| S19 Execution, Task Graph, Scheduler, Supervisor | Não iniciada (a tentativa ainda vive dentro da Task) | Stage E |
| S20 Context e comunicação multiagente | Não iniciada | Stage E |
| S21 Isolamento e worktrees | Não iniciada | Stage E |
| S22 Capabilities, router e policies | Não iniciada | Stage F |
| S23 Spawning, permissões e autonomia | Não iniciada | Stage F |
| S24 Observabilidade e timeline | Não iniciada | Stage F (parte pode antecipar-se para diagnóstico no Stage A) |
| S25 Integração e QA multiagente | Não iniciada | Substituída pelos critérios de saída de cada estágio |

## 6. Decisões

| # | Decisão | Status |
| --- | --- | --- |
| D-01 | Claude Code é o runtime de referência | Adotada provisoriamente; confirmar com o usuário |
| D-02 | Conclusão de Task exige verificação por evidência (checagem configurada ou revisão explícita) | **Aprovada em 2026-10-19.** Desenho no WP-07 |
| D-03 | Windows primeiro. Linux e macOS só depois do Stage C | Mantida |
| D-04 | F-01 reverte o ADR 0004 ("Sem Remove"): remoção de agente passa a existir na UI | Implementada (QA); confirmar produto, verificar se está commitada e atualizar o ADR 0004 |
| D-05 | Documentação em português; identificadores em inglês | Mantida |
| D-06 | O pipeline autônomo (`Planning/next-session.md` e hooks de commit) fica suspenso até ser adaptado a este plano e revisado quanto a permissões e prompt injection | **Aprovada em 2026-10-19.** Suspensão executada no WP-04 |
| D-07 | Alterações não commitadas são triadas antes de novas mudanças de código. Os dois arquivos de `Planning/` e a exclusão de `.cortex/` e `target/` são commitados. Landing, vídeo, skills e documentos de produção ficam fora deste ciclo, para commits separados depois | **Aprovada em 2026-10-19.** Execução no WP-04 |
| D-09 | Claude Code é usado só em tarefas simples nas execuções reais (WP-06 e WP-08). As execuções são alternadas com OpenCode. Essa alternância não conta como validação do segundo runtime (Stage D) | **Aprovada em 2026-10-19.** Limite de custo: 10 execuções, com teto por execução |
| D-08 | Cortex não é sandbox de sistema operacional. Reduz risco por política, isolamento e controle de processos, e isso deve ser dito ao usuário | Mantida |

## 7. Validação

Antes de declarar um item de saída cumprido, deve existir evidência registrada:
- teste automatizado reproduzível; ou
- roteiro manual com resultado, data, versão e artefatos (logs, contagens, diffs).

**Não contam:** "compila"; "passa só com mocks"; "funciona com o PATH do meu terminal"; "a UI mostra algo parecido com o estado"; "reiniciar resolve".

**Roteiro de regressão mínimo** (executado em toda mudança que toque processo, estado ou recovery): criar agente → iniciar Claude Code até `READY` → ver saída → parar → confirmar zero processos órfãos.

## 8. Fora de escopo e riscos aceitos

- **Fora até o Stage C:** Linux e macOS, nuvem, execução remota, multiusuário, marketplace, equipes, sandbox forte de sistema operacional.
- **Risco aceito:** um runtime que ignora as restrições do adapter continua sendo risco (I17, D-08).
- **Dependência externa:** Claude Code, Codex e OpenCode mudam sem aviso. Adapters devem detectar a versão e falhar de forma explícita (`Unsupported` ou `BLOCKED`), nunca em silêncio.
- **Custo:** testes com CLIs reais consomem tokens. Autorizados em 2026-10-19 para até 10 execuções pequenas, com Claude Code e OpenCode alternados (D-09), e teto por execução.

## 9. Modelo de ameaças (resumo)

Premissa: agentes e o conteúdo que leem podem ser comprometidos, enganados ou errar.

| Ameaça | Controle |
| --- | --- |
| Comando destrutivo, exclusão, force push, deploy | Classificação de risco; confirmação humana; permissões mínimas no adapter (I17) |
| Prompt injection em arquivo, saída ou web | Enforcement no Core, não no prompt; origem marcada como não confiável; ação sensível exige permissão independente (I16, I20) |
| Vazamento de segredo | Redação; allow-list de variáveis de ambiente (I19) |
| Acesso a outro projeto | Escopo por projeto; diretório de trabalho restrito |
| Bypass por MCP ou CLI | Enforcement único no Core (I16) |
| Escalada via hook, skill ou behavior | Não elevam privilégio (I18); mudanças auditadas |
| Negação de serviço local | Reservas, limites e timeouts (I14, I15) |
| Exposição remota do MCP | OAuth 2.1 por túnel do usuário. **Não auditado**; pré-requisito antes de divulgar |

Princípios: menor privilégio por padrão; fail closed; auditoria de decisões sensíveis; segredos nunca em claro.

## 10. Windows

- Árvore de processos encerrada por Job Object. PTY via ConPTY. Nenhum filho sobrevive ao Cortex sem registro.
- Caminhos com espaços e acentos; encoding explícito de stdout e stderr; sem encadeamento de shell desnecessário.
- Falhas de rename por arquivo bloqueado são retentadas com teto (já existe em `filesystem.rs`).
- Sem polling agressivo; watchers únicos; buffers limitados.
- Processos são recursos caros. Preferir processo persistente quando o runtime permitir. Não reutilizar sessão sem garantia de isolamento de contexto.

## 11. Definition of Done e correção de problemas

Uma entrega está pronta quando todos os itens forem verdadeiros:
- Integrada ao caminho real (composition root, API do Cortex, superfícies), sem código órfão.
- Fluxo real executado de ponta a ponta, incluindo a falha relevante (kill, reinício, erro de runtime) quando a mudança tocar esse caminho.
- Invariantes afetadas verificadas por teste ou asserção.
- Sem processo órfão após os testes; sem segredo em código, logs ou fixtures.
- Diff revisado, só com arquivos necessários; documentação e ADR atualizados quando houver decisão.
- Limitações reais e mudanças de configuração ou migração anotadas no relatório.

**Problemas encontrados durante o trabalho:**
1. Defeito crítico de segurança, perda de dados, processo ou integridade de estado que afete o caminho atual: corrigir na mesma entrega, quando for seguro.
2. Defeito direto da tarefa: corrigir no escopo.
3. Defeito pequeno e relacionado, cuja correção reduz risco: corrigir se a mudança for limitada e verificável.
4. Defeito não relacionado, grande ou arriscado: registrar no TODO e seguir, a menos que deixe o trabalho atual inseguro ou inválido.

Nenhum problema é adiado por "pertencer a outro estágio".

## 12. Configuração de execução

Cada pacote de trabalho no TODO indica modelo e esforço. Usar só os disponíveis: `opus` (Opus 5.5), `sonnet` (Sonnet 5.5) e `haiku` (Haiku 5.5); níveis de esforço `low`, `medium`, `high`, `xhigh` e `max`.

# Cortex — Sprint de orquestração de agentes

**Duração:** 16 sessões consecutivas de implementação.  
**Retomada:** sessão 05; sessões 01–04 preservadas.  
**Objetivo:** transformar o fluxo atual de Objective → Task → Agent em uma orquestração confiável de múltiplos agentes, com execução concorrente limitada, comunicação controlada, isolamento de mudanças, supervisão recuperável e aprovação humana clara.

## Direção de produto

O Cortex deve coordenar trabalho real entre agentes: decompor um objetivo em tarefas ligadas por dependências, escolher agentes compatíveis, executar em paralelo sob limites, transmitir contexto e resultados, conter conflitos, recuperar falhas e apresentar decisões verificáveis ao usuário. O usuário continua dono das permissões e das ações irreversíveis.

Implementar capacidades de ponta a ponta, não apenas criar abstrações. Cada sessão deve alterar comportamento executável e entregar testes automatizados junto com a implementação. Uma sessão não pode ser dedicada apenas a validação, documentação ou planejamento.

## Base inspecionada

- Repositório privado: `arturjoaodaros-dev/Cortex`, branch padrão `main`; plano consultado no snapshot de 2026-10-21.
- Rust workspace em camadas (`cortex-domain`, `cortex-application`, `cortex-infrastructure`, adapters de runtime, `cortex-mcp`, `cortex-bootstrap`) e UI React/Tauri em `apps/desktop`.
- Existe orquestração de Objectives/Tasks, dependências, tentativas, despacho a Agents `READY`, limites básicos de paralelismo, roteamento e cancelamento.
- A entidade Execution ainda vive como tentativa dentro de Task. O domínio `Orchestrator` é dono das transições; a Application executa I/O e runtime.
- Sessão 04, segundo `Planning/TODO.md`: quatro testes do WP-07 adicionados e corrida em `orphans.rs` corrigida. WP-07 está implementado, mas falta validação no app e uma execução real autorizada.
- As sessões antigas 01–04 não são recriadas. O histórico e código já concluídos não serão reescritos.

## Plano de 16 sessões

| Sessão | Entrega de código | Resultado visível |
|---|---|---|
| 01–04 | Concluídas antes desta retomada | Preservar; conferir registros antes de qualquer edição |
| 05 | Completar fluxo de verificação de Task no app/MCP e fechar lacunas de operação | Aprovar/repetir Task bloqueada; estado de conclusão baseado em evidência |
| 06 | Tornar Execution uma entidade persistida de primeira classe com migração compatível | Tentativas têm identidade, estado e histórico próprios |
| 07 | Agendador de DAG com elegibilidade, prioridade, fairness e despacho determinístico | Dependências e prioridades realmente governam a ordem de execução |
| 08 | Paralelismo limitado por reservas de recursos e início coordenado | Várias Tasks executam sem exceder quotas ou duplicar despacho |
| 09 | Message Bus de agente para agente, com escopo por projeto/Objective | Delegação e mensagens rastreáveis, limitadas e sem bypass de permissão |
| 10 | Contexto e artefatos de handoff entre Tasks | Consumidores recebem resultados tipados e referências seguras |
| 11 | Isolamento por worktree e leases de arquivos | Tasks paralelas não sobrescrevem a mesma árvore de trabalho |
| 12 | Supervisor para timeout, retry, backoff, heartbeat e falha | Execuções paradas ou falhas recuperam de forma previsível |
| 13 | Roteamento por capabilities, carga e saúde do runtime | Agente escolhido por requisito explícito, com motivo observável |
| 14 | Planner de decomposição com DAG proposto e aprovação humana | Objetivo vira plano executável; nada inicia antes da aprovação |
| 15 | Controle de fluxo: pause, cancel, resume e reassign com propagação | Operador controla o Objective inteiro e cada Task sem estados órfãos |
| 16 | Painel de orquestração e API MCP integrados ao fluxo | Fluxo multiagente operável e inspecionável de ponta a ponta |

## Invariantes obrigatórios

1. `Orchestrator` continua dono único do ciclo de vida de Task; não mover transições para UI, MCP, runtime ou subscriber.
2. Agent, Task, Execution, Runtime Session e Process são conceitos distintos. Estado de uma entidade não substitui o de outra.
3. Estado persistido tem `schema_version`, gravação atômica e migração explícita; recovery é idempotente.
4. Despacho é idempotente. Uma Task não ganha duas execuções ativas; reservas são liberadas em todos os caminhos terminais.
5. Filas, mensagens, tentativas, concorrência, espera e saída possuem limites e timeouts configuráveis ou documentados.
6. Capabilities ausentes significam `Unsupported`; nunca simular compatibilidade entre CLIs.
7. Saída de agente é dado não confiável. Permissões são decididas no Core; mensagem, hook ou planner não pode elevá-las.
8. Ação destrutiva ou externa exige aprovação explícita. Pause/cancel é cooperativo, idempotente e tem prazo de encerramento.
9. Cada decisão relevante emite evento com `correlation_id`, motivo e IDs estáveis; segredos são redigidos.
10. Sem depender de chamadas de modelo em testes unitários. Runtime fake controla turnos, erros, atrasos e cancelamento.

## Definição de pronto por sessão

- O prompt foi executado no repositório real após leitura das instruções e `git status`.
- Há mudança funcional em código de produção, com testes de sucesso, falha e concorrência/cancelamento/recovery quando aplicável.
- Testes focados passam; expandir para crates/UI afetados. Rodar `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` e suítes relevantes quando o ambiente permitir. Relatar resultados reais.
- Mudanças têm escopo pequeno, respeitam arquitetura e preservam arquivos e histórico anteriores.
- Há registro sucinto no TODO/ADR apropriado quando a implementação muda contrato ou decisão arquitetural.
- Relatório inclui arquivos, comandos/resultados, limites, decisão e handoff da próxima sessão.

## Orçamento e uso de runtimes reais

O `Planning/TODO.md` autoriza até dez execuções reais simples, alternando Claude Code e OpenCode, com teto por execução. Não ultrapassar esse limite. Testes não devem invocar modelos sem necessidade. Usar execução real só quando a sessão depender dela, registrar teto/custo disponível e interromper antes de qualquer gasto fora do limite. Se credencial, UI ou ambiente impedir a conclusão real, continue a implementação e os testes locais da sessão e anote exatamente o que ficou pendente; não transforme a próxima sessão em validação isolada.

## Dependências e limites de escopo

- Sessões 05–08 entregam o núcleo confiável de execução e scheduling.
- Sessões 09–11 acrescentam cooperação e isolamento sobre o scheduler já testado.
- Sessões 12–15 tornam o ciclo operacional resiliente e controlável.
- Sessão 16 integra superfícies e completa o fluxo visível.
- Cada sessão pode corrigir defeito de segurança ou integridade encontrado no próprio escopo. Não incluir redesign visual amplo, marketplace, cloud, Linux/macOS, novos runtimes sem necessidade ou refatorações sem relação com a entrega.
- Se uma decisão irreversível ou incompatibilidade importante não puder ser resolvida pelo Plan/ADR e evidência do código, pare antes de implementá-la, registre a menor pergunta necessária e não marque a sessão como concluída.

## Registro da sessão 16 (2026-10-29)

**Entregue.** O operador inspeciona e controla uma execução multiagente do Objective até os resultados, pela tela e pelo MCP, sobre a mesma API de aplicação (ADR 0034, issue Linear WIT-17):
- **Ações.** Pausar (`drain` ou `interrupt`), retomar, cancelar o Objective e reatribuir uma Task existem agora nas duas superfícies (quatro tools novas no MCP, 31 no total; três comandos novos no Tauri); aprovar o plano e iniciar são `approve_proposal` e `create_objective`; resolver uma Task bloqueada é `approve_task`, `retry_task` e `reassign_task`. Nenhuma regra nasceu fora do Core.
- **Mesmo estado.** O DTO da janela alcançou o JSON do MCP (saídas, caminhos, prazo, modelo, integração, movimentos, fluxo, e por tentativa handoff e worktree) e um teste de paridade com Core real compara os dois campo a campo depois de decisões tomadas por um lado e pelo outro. Ele achou duas diferenças reais, já corrigidas (as exclusões do roteador e o tipo do erro `objective.state_conflict`).
- **Telas.** Pause, Interrupt, Resume e a linha do que a pausa fez; o grafo de dependências como linha por Task (passo, depois de, destrava); Move; evidência estendida (por que concluiu, o que entregou, onde rodou, decisões e movimentos). Os eventos de decisão e de handoff atualizam a tela, e uma leitura depois da assinatura fecha a brecha do evento que veio antes de alguém ouvir.
- **Testes.** Fan-out em paralelo, pausa que interrompe, retomada na tentativa seguinte e evidência de toda Task; falha, reatribuição, retentativa e aprovação; cancelar o Objective e agente negado; 16 testes de tela. Resultados, contagens e mutações em `Planning/baseline.md`, "Execução da sessão 16".
- **Execução real (D-09).** Quatro execuções, registradas em `Planning/wp06-run.md`: o OpenCode não pôde rodar (limite gratuito do provedor); o Claude Code fez um fan-out de quatro Tasks com duas em paralelo, pausa e retomada pela tela, e uma interrupção e um cancelamento reais em 0,7 s, sem processo órfão. Nada disso foi alegado além do que se viu: o clique foi disparado por script, e o planner real, o movimento e a recuperação de queda com runtime real não foram exercitados.

**Limites que ficam.**
- A paridade automática vai até a Task; as tentativas (`routing`, `verification`, `handoff`, `workspace`, `model`) usam as mesmas expressões nas duas projeções, mas não são comparadas campo a campo (o crate desktop não pode criar uma `Execution`). `routing` tem duas formas, com os mesmos fatos.
- O MCP não tem feed incremental de Objective e Task: o cliente lê o snapshot e compara `flow.generation`.
- O grafo é uma linha de texto, não um desenho; a tela não cria Objectives com várias Tasks, saídas ou caminhos (só o MCP); propor e aprovar um plano continua pelo MCP.
- D-09 está esgotado se a unidade for o turno de modelo (10 de 10) e em 6 de 10 se for o cenário (convenção de `wp06-run.md`).
- Cada pausa é do Objective inteiro e o prazo de encerramento é a constante de 30 s (ADR 0033).

**Próximos itens, condicionados a evidência.**
- Se um cliente MCP precisar reagir sem pesquisar, medir quanto ele pesquisa e só então desenhar um feed com cursor reaproveitando `generation`.
- Se um plano com muitas Tasks ficar difícil de ler na linha de grafo, desenhar o grafo; a linha dá o passo e as ligações, que são o que o desenho precisaria.
- Se alguém precisar propor e aprovar sem o MCP, a tela de revisão e edição do DAG de uma proposta (ADR 0031) é o item.
- Decidir a unidade do limite de D-09 antes de qualquer nova execução real; só então tentar mover uma Task e recuperar uma queda com runtime real, e repetir a pausa no OpenCode quando houver cota.
- Se a paridade de tentativas importar, dar ao crate desktop uma fixture de `Execution` vinda de `cortex-application` (só para testes), sem abrir o domínio à apresentação.

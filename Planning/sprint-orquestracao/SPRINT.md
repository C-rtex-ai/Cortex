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

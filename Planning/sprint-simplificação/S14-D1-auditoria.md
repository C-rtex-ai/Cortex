# S14 · Dia 1 — Auditoria de interface e funcionalidades

## Objetivo

Produzir um diagnóstico verificável da interface atual, da navegação e dos fluxos de uso, identificando funcionalidades quebradas, incompletas, redundantes ou sem valor demonstrável. Este dia prepara decisões dos dias seguintes; não reestruture a aplicação inteira.

## Instruções

1. Inspecione primeiro as instruções do repositório (`AGENTS.md`, `CLAUDE.md` ou equivalentes), a estrutura, o estado Git, a documentação de produto/arquitetura, os testes e os pontos de entrada da UI. Preserve alterações preexistentes.
2. Siga, na medida suportada pelo código, os caminhos de navegação e tente confirmar o comportamento de Agents, Tasks, Approvals, Context, Processes, Runtimes, Resources, Events, MCP, Tools, Skills, Behaviors e Hooks. Use testes, execução local e inspeção de chamadas/estados existentes; não deduza funcionamento apenas pelo rótulo.
3. Registre para cada área: localização atual, finalidade visível, dependências/consumidores, comportamento confirmado, defeitos ou lacunas, impacto ao usuário e recomendação (manter, integrar, corrigir, simplificar ou propor retirada). Para Context e Resources avalie explicitamente implementar ou retirar; Events, Tools e Runtimes avalie integração nas áreas propostas; Approvals avalie simplificação; MCP avalie gerenciamento e conexão.
4. Avalie o fluxo completo de selecionar projeto, criar tarefa, escolher agente ou modo automático, acompanhar execução e revisar resultado/aprovações. Identifique que estado e ações faltam em cada etapa.
5. Proponha o agrupamento-alvo: Workspace (Agents, Tasks), Activity (Processes, Events), Control (Approvals, Permissions), Extensions (MCP, Tools, Skills, Behaviors, Hooks) e Settings (Runtimes, Resources, Models, Account). Trate-o como hipótese a validar com evidências, não como ordem para mover telas sem critério.
6. Faça apenas correções pequenas e seguras necessárias para confirmar a auditoria. Não acrescente integrações, modelos ou módulos e não altere o comportamento de orquestração, CLIs, KEV-4B ou permissões.

## Critérios de aceitação

- Todas as áreas listadas foram avaliadas e cada conclusão relevante tem evidência reproduzível ou está marcada como não verificada.
- O relatório diferencia defeito confirmado, comportamento desconhecido e decisão de produto; não afirma que UI visual equivale a funcionalidade completa.
- Há inventário de rotas/entradas e dependências que os próximos dias podem usar para evitar regressões.
- Nenhuma remoção destrutiva ou mudança ampla foi feita nesta sessão.

## Entrega e handoff

Informe arquivos alterados, verificações executadas e resultados, achados por área, riscos, bloqueios e recomendações priorizadas para o Dia 2. Não invente testes, resultados ou evidências.


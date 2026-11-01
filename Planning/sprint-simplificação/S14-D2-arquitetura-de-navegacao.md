# S14 · Dia 2 — Arquitetura da nova navegação

## Objetivo

Definir uma arquitetura de navegação simples e consistente, baseada na auditoria do Dia 1 e no código real. Entregar uma decisão implementável para as cinco áreas: Workspace, Activity, Control, Extensions e Settings.

## Instruções

1. Inspecione as instruções do repositório, estado Git e arquitetura atual antes de qualquer mudança; leia a auditoria e confirme no código os componentes, rotas e dependências citados. Preserve trabalho não relacionado.
2. Mapeie rotas, menus, permissões, deep links, estado persistido, comandos/atalhos e pontos de entrada externos. Identifique compatibilidade exigida por CLIs e fluxos existentes.
3. Para cada área-alvo, defina subáreas e responsabilidade: Workspace (projetos, agents, tasks), Activity (processes e events), Control (approvals e permissions), Extensions (MCP, tools, skills, behaviors, hooks), Settings (runtimes, resources, models, account). Ajuste o mapeamento somente quando evidências do produto/repositório justificarem; registre a justificativa.
4. Especifique tratamento de áreas sem função comprovada: não as apresente como prontas; proponha destino (corrigir, integrar, manter em estado explicitamente indisponível, ou retirada segura). Para remoção, liste consumidores, compatibilidade, dados e plano reversível.
5. Defina estados de navegação, hierarquia, nomes, comportamento em telas estreitas, indicação da área ativa e comportamento de páginas sem acesso/sem dados/erro. Mantenha o usuário no controle de decisões de permissão.
6. Se uma decisão de implementação exigir mudança, faça apenas alterações pequenas de estrutura/contratos que não antecipem o Dia 3. Não altere motor de orquestração, execução de CLI, roteamento KEV-4B ou política de permissões.

## Critérios de aceitação

- A proposta mapeia cada item da navegação atual para uma área ou apresenta uma decisão explícita e segura para sua retirada.
- Responsabilidades não se sobrepõem sem necessidade; nomes e caminhos são compreensíveis sem conhecer componentes internos.
- Rotas, deep links, permissões e compatibilidade relevantes estão documentados para implementação.
- A proposta pode ser implementada incrementalmente e inclui um caminho de retorno para mudanças de navegação persistida.

## Entrega e handoff

Registre a arquitetura decidida, a tabela de migração atual→alvo, decisões e evidências, arquivos alterados, verificações/resultados, riscos e bloqueios. Indique precisamente os componentes e contratos que o Dia 3 deve implementar.


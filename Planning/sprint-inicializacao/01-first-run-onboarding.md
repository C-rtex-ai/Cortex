# Sessão 01 — First Run & Onboarding

## Contexto e objetivo

Você está implementando no produto Cortex existente. Torne o primeiro acesso compreensível e adaptável para que um desenvolvedor saiba por onde começar, configure preferências básicas e possa chegar à conexão de ambiente/projeto sem assistência. Implemente no checkout; não entregue apenas um plano.

## Diagnóstico inicial obrigatório

Antes de editar: leia `AGENTS.md`, `CLAUDE.md` e instruções locais; examine planejamento e estado Git; identifique framework e pontos de entrada da UI, navegação, armazenamento/preferências, estados de usuário, componentes visuais, fluxos existentes de primeiro uso e seus testes. Confirme a arquitetura e os limites de responsabilidade no código. Registre os achados e lacunas; não recrie onboarding se já existir.

## Escopo funcional

- Criar ou completar um fluxo de primeiro acesso que reconheça primeira execução e permita retomada após fechar/reiniciar o app.
- Apresentar tutorial interativo curto, contextual e executável, usando ações reais do produto quando disponíveis.
- Solicitar somente configuração inicial útil ao fluxo atual. Incluir entrevista breve sobre ferramentas, tipo de projeto e preferência de colaboração; cada pergunta deve poder ser pulada, sem bloquear o uso.
- Permitir pular tutorial/entrevista, voltar quando seguro e concluir configuração depois. Diferenciar claramente “pular por agora” de salvar uma resposta vazia.
- Adaptar próximos passos a respostas e capacidades detectadas, sem presumir que uma CLI, provedor ou projeto estejam configurados.
- Persistir progresso/preferências via mecanismo existente, com versão ou migração compatível quando necessária. Oferecer reentrada acessível ao tutorial/preferências.
- Estados explícitos de carregamento, vazio, erro, retomada e conclusão; texto acessível, navegação por teclado e feedback de progresso sem criar etapa artificial.

## Plano de implementação

1. Trace o caminho desde inicialização até a primeira tela e encontre a fonte de verdade de “onboarding concluído”.
2. Defina etapas pequenas alinhadas à navegação existente; mantenha independentes entrevista, tutorial e configuração opcional.
3. Integre persistência e retomada com APIs existentes; evite bloquear o app em dependências externas.
4. Conecte as ações do tutorial aos fluxos reais disponíveis e indique honestamente recursos ainda não configurados.
5. Implemente interface seguindo os componentes, identidade visual e convenções atuais.
6. Cubra persistência, pulo, retomada, erros e caminho completo com testes; execute validações pertinentes.

## Requisitos técnicos

- Mantenha estado de UI separado de estado de domínio; não introduza lógica de produto no componente visual se a arquitetura usar comandos/serviços.
- Persistência idempotente e tolerante a dados antigos/incompletos; não sobrescreva configuração existente.
- Não colete dados pessoais ou conteúdo de código na entrevista. Explique o uso das respostas e mantenha apenas preferências necessárias.
- Sem rede obrigatória para concluir etapas locais. Sem telemetria nova sem suporte e política já existentes.
- Respeite o sistema de permissões e aprovações, a orquestração, KEV-4B e CLIs suportadas. Não altere seus contratos nesta sessão.

## Critérios de aceitação

- Primeiro uso abre o onboarding; instalações existentes preservam configuração e migram com segurança.
- Usuário consegue concluir, pular qualquer pergunta, fechar e retomar sem perder estado nem ficar preso.
- Tutorial conduz por ações reais disponíveis e encaminha para configurar ambiente/projeto; não afirma que configuração ocorreu quando não ocorreu.
- Preferências são persistidas pelo mecanismo existente e podem ser revisadas depois.
- A interface é adaptativa, acessível e visualmente consistente com o Cortex.
- Testes provam conclusão, pulo, retomada, migração/compatibilidade e erro de persistência.

## Testes obrigatórios

- Testes unitários de progresso, gravação/restauração, respostas puladas e configurações preexistentes.
- Testes de UI/integração do fluxo principal, retomada, conclusão e falha recuperável.
- Execute os verificadores existentes para as áreas alteradas (formatador, lint, tipos e/ou suíte apropriada). Não adicione ferramentas ou dependências de teste redundantes.

## Restrições e não objetivos

Não implementar OAuth, detecção de CLIs, importação de repositório, criação/executação de tarefa ou telemetria. Não redesenhar a navegação global nem substituir a identidade visual. Não inventar perguntas obrigatórias nem solicitar segredos. Não remover onboarding/configurações existentes.

## Relatório final

Informe: arquivos modificados; etapas e comportamentos implementados; testes/comandos realmente executados e resultados; decisões sobre persistência/compatibilidade; limitações ou bloqueios; handoff técnico relevante para a sessão 02. Não declare sucesso sem evidência.

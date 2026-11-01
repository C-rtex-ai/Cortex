# S14 · Dia 5 — Fluxo principal de projeto, tarefa, execução e revisão

## Objetivo

Fazer o caminho principal do Cortex funcionar de ponta a ponta: selecionar projeto, criar tarefa, escolher agente ou modo automático, acompanhar a execução e revisar o resultado, mantendo as decisões e permissões necessárias visíveis.

## Instruções

1. Inspecione instruções do repositório, estado Git, decisões e handoffs dos Dias 1–4, código de UI e contratos das camadas envolvidas. Reproduza o fluxo atual antes de alterá-lo.
2. Mapeie para cada etapa os dados de entrada, estados, erros, ações disponíveis, navegação e contratos. Reuse componentes e serviços existentes; mantenha a UI como camada de apresentação e preserve os limites arquiteturais.
3. Garanta que o usuário possa selecionar um diretório/projeto válido, descrever uma tarefa e escolher agente/CLI ou modo automático, com configuração suportada claramente apresentada. No modo automático, mantenha KEV-4B e seu roteamento intactos; não substitua decisões automáticas por comportamento inventado.
4. Durante a execução, apresente status, progresso, saída/terminal e decisões relevantes usando fontes reais de estado. Permita chegar às aprovações quando necessárias. Diferencie pendente, executando, sucesso, falha, cancelamento e recuperação conforme estados que o sistema suporta.
5. Na revisão, apresente resultado e alterações realmente produzidas; habilite aceitar/aprovar ações somente pelos contratos e controles de permissão existentes. Não simule diff, saída, conclusão ou aprovação. Trate tarefas sem mudanças e erros de forma clara.
6. Mantenha suporte às CLIs e agentes já compatíveis. Não introduza integração, modelo, módulo ou novo estado paralelo. Execute verificações relevantes para projeto, criação, despacho, acompanhamento, aprovação e revisão.

## Critérios de aceitação

- O fluxo completo pode ser percorrido com dados reais desde a escolha do projeto até a revisão, ou cada impedimento externo é reproduzido e delimitado.
- Estados e erros apresentados correspondem ao estado real; usuário pode entender o próximo passo sem conhecer Event Bus, Runtime Manager ou Decision Engine.
- Roteamento automático KEV-4B, compatibilidade de CLIs, orquestração e controles de permissão permanecem intactos.
- Revisão/aprovação não confirma nem executa ações além do que o usuário autorizou.

## Entrega e handoff

Registre o percurso verificado, lacunas corrigidas, arquivos, testes/verificações e resultados, riscos e bloqueios. Indique ao Dia 6 os cenários de regressão prioritários e o que ainda depende de ambiente/credenciais externas.


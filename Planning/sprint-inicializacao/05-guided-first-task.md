# Sessão 05 — Guided First Task

## Contexto e objetivo

Completar a primeira experiência de orquestração Cortex: criar uma tarefa vinculada a um projeto, escolher agente/runtime ou modo automático, configurar opções disponíveis, acompanhar execução e revisar evidências/alterações. Preserve o modelo e ciclo de vida já existentes; não crie um caminho de execução paralelo.

## Diagnóstico inicial obrigatório

Leia instruções e planejamento do repo; trace modelos e transições de Objective, Task, Execution, Agent e sessão/processo Runtime; localize comandos de criação, KEV-4B, políticas de permissão/aprovação, despacho, retomada, eventos, UI de execução, diffs/evidências e testes. Verifique resultados das sessões 01/03/04 no checkout real. Mapeie o ciclo inteiro antes de alterar código.

## Escopo funcional

- Criar primeira Task com objetivo claro, validação do projeto ativo e configuração proporcional ao fluxo atual.
- Permitir selecionar agente suportado ou modo automático KEV-4B; mostrar motivo/estado da seleção conforme capacidade existente, sem redefinir regras de roteamento.
- Expor modelo e esforço somente se forem configuráveis no contrato/runtime atual; mostrar opções válidas por agente e defaults explícitos.
- Iniciar execução através do Orchestrator existente; apresentar permissões/aprovações exigidas antes de ações protegidas e manter controles de cancelar/retomar existentes.
- Acompanhar estados, eventos e falhas com progresso baseado em fatos; suportar encerramento/reabertura do app se recuperação existir.
- Encerrar com revisão do resultado, evidências, arquivos/diff disponíveis e estado inequívoco. Usuário decide próximos passos; não commitar automaticamente.

## Plano de implementação

1. Desenhe o fluxo e relacione cada etapa com API/evento atual; identifique lacunas sem substituir contratos estáveis.
2. Reutilize criação e despacho de Task, seleção de projeto, configuração do agente e stream/event bus.
3. Faça validação prévia de disponibilidade/configuração de runtime e do contexto do projeto.
4. Implemente tela de criação compacta e acompanhamento com estados de carregamento, aprovação pendente, execução, erro, cancelamento e conclusão.
5. Conecte evidências reais da execução à revisão e ofereça recuperação segura quando possível.
6. Cubra ciclo de sucesso, bloqueios, cancelamento, reinício e saída para revisão; rode testes e validação da integração.

## Requisitos técnicos

- Orchestrator do domínio continua dono das transições de Task; Application continua fazendo I/O; preserve entidades Agent, Task, Execution, Runtime Session e Process distintas.
- Não reportar tarefa como concluída sem evidências conforme regra atual. Progresso pode ser indeterminado: não inventar percentual quando não há métrica.
- Idempotência de comandos, controle de concorrência e eventos tardios segundo mecanismos existentes; não duplicar ou perder execuções em retry/restart.
- Modo automático usa KEV-4B atual; seleção manual só apresenta combinações realmente suportadas. Não contornar aprovação para “facilitar a primeira tarefa”.
- Execução de ferramentas continua isolada pelo runtime suportado e sujeita a permissões. Segredos não entram em prompts, traces ou logs.
- Estado visual respeita identidade/padrões existentes e é acessível por teclado; não transformar o fluxo em wizard excessivo.

## Critérios de aceitação

- Usuário consegue iniciar tarefa no projeto ativo em modo automático ou com uma combinação suportada.
- Modelo/esforço só aparecem quando aplicáveis, e configuração inválida é detectada antes do despacho.
- Aprovações existentes são apresentadas e respeitadas; progresso reflete eventos/status reais.
- Cancelar, falhar e retomar seguem sem duplicar execução ou declarar sucesso indevido.
- Revisão mostra resultado, evidências e diff/arquivos disponíveis sem commitar automaticamente.
- Testes cobrem transições principais e integração UI → aplicação → Orchestrator/runtime por seams existentes.

## Testes obrigatórios

- Testes do caso de uso para criação, roteamento automático/manual, configuração inválida, aprovação e prova de conclusão.
- Testes de estado de UI para carregando, aguardando aprovação, rodando, falha, cancelado e concluído com evidências.
- Testes de idempotência/recovery para ação repetida e eventos tardios onde a arquitetura expõe esses seams.
- Execute testes de integração existentes relevantes e verificações de build/lint/tipos; registre limites do ambiente.

## Restrições e não objetivos

Não reimplementar scheduler, runtime manager, autorização, roteador, histórico/diff ou modelo de tarefas já existente. Não expandir para GitHub, commit, PR, colaboração avançada ou geração automática de objetivos. Não enfraquecer aprovação ou isolamento para reduzir cliques.

## Relatório final

Informe arquivos modificados; fluxo fim a fim e APIs reaproveitadas; política de agente/modelo/esforço; testes executados e resultados; recuperação testada; decisões e bloqueios; handoff técnico à sessão 06/07.

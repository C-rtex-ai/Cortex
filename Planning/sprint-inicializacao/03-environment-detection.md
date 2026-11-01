# Sessão 03 — Environment Detection

## Contexto e objetivo

Permita que a pessoa entenda se o ambiente local consegue executar seus agentes: detectar CLIs/runtime/dependências existentes, identificar versões e diagnosticar configuração incompleta com orientações práticas. A detecção deve ser segura, transparente e não alterar o sistema por conta própria.

## Diagnóstico inicial obrigatório

Leia instruções do repositório e verifique estado Git, adaptadores de runtime, catálogo de CLIs suportadas, resolução de executáveis/PATH, verificações de saúde, configuração do usuário, execução de processos e testes existentes. Confirme suporte de plataformas e comportamento em Windows no código. Descubra como versões e capacidades são representadas antes de propor modelos novos. Não duplique detectores ou adaptadores.

## Escopo funcional

- Detectar CLIs explicitamente suportadas e runtimes necessários por caminho resolvido; distinguir ausente, encontrado, não executável, versão incompatível/desconhecida e instalação incompleta.
- Identificar versões por comando seguro, limitado por tempo e sem executar tarefas do agente.
- Verificar dependências essenciais e capacidades requeridas para cada CLI, incluindo casos em que binário está instalado mas autenticação/configuração local falta.
- Apresentar diagnóstico por ferramenta com caminho/versão, causa provável, severidade e instruções seguras para resolver/reexaminar.
- Permitir reexaminar sob demanda e refletir alterações de ambiente de forma controlada.
- Conservar compatibilidade com Claude Code, Codex, OpenCode e outros adaptadores registrados; expor disponibilidade sem alterar o roteador.

## Plano de implementação

1. Localize a fonte de verdade de runtimes, resolução de CLI, versões e requisitos.
2. Defina resultados tipados e estados diagnósticos sem colapsar ausência, timeout e erro de permissão.
3. Integre a detecção a serviço/porta apropriados e à UI existente, mantendo chamadas lentas fora da thread visual.
4. Proteja execução: caminho conhecido, sem shell desnecessário, timeout, ambiente mínimo, cancelamento e saída sanitizada.
5. Acrescente orientações específicas e rechecagem sem instalar, autenticar ou alterar arquivos automaticamente.
6. Teste múltiplas plataformas, respostas malformadas, caminhos e falhas; execute verificações atuais.

## Requisitos técnicos

- Use adaptação por plataforma existente, resolução PATH consistente e comparação de versões sem suposições específicas de locale. Para Windows, cobrir `.exe`, espaços, PATH herdado e processos filhos.
- Comandos de identificação devem ser não interativos, com deadline e limite de stdout/stderr. Não use shell concatenado com dados de caminho ou entrada do usuário.
- Redija paths ou dados sensíveis em logs conforme política existente; nunca exponha variáveis de ambiente ou segredos.
- Não instalar, atualizar, autenticar ou editar configurações de CLI automaticamente. Instruções devem ser revisáveis e apontar para o método oficial conhecido dentro do produto/documentação disponível.
- Detecção não pode disparar uma tarefa nem contornar permissões, approvals ou o roteador KEV-4B.

## Critérios de aceitação

- Cada CLI suportada recebe estado inequívoco, versão quando disponível e razão acionável quando a detecção falha.
- Timeout, ausência, falta de permissão, versão inesperada e resposta inválida não travam a UI nem causam falso “pronto”.
- Rechecagem atualiza estado sem apagar preferências existentes nem criar processos órfãos.
- No Windows, paths com espaços e executáveis nativos são resolvidos de modo seguro.
- Roteamento, permissões, aprovações e adaptadores não mudam inadvertidamente.
- Cobertura inclui cada estado diagnóstico relevante e sanitização de saída.

## Testes obrigatórios

- Testes unitários da classificação de versões, parsing de saída e estados de erro.
- Testes de integração com executáveis falsos/fakes para timeout, falha, instalação incompleta, PATH e recaptura.
- Testes específicos para resolução de caminho no Windows quando o harness permitir; se não, justifique o limite e valide com testes portáveis.
- Execute formato, lint/tipos/build e suíte pertinente existentes; registre resultados reais.

## Restrições e não objetivos

Não fazer instalação automática, onboarding completo, escolha de projeto ou autenticação OAuth. Não substituir adaptadores/runtime manager nem alterar algoritmo KEV-4B. Não mostrar logs completos de processos nem usar detecção para coletar inventário remotamente.

## Relatório final

Informe arquivos modificados; CLIs/runtimes e estados detectados; timeouts e limites usados; testes/comandos executados e resultados; verificação de Windows; riscos ou bloqueios; handoff para seleção de projeto/agentes na sessão 04/05.

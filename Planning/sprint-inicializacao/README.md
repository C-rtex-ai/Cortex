# Cortex — Sprint de Inicialização

Pacote de sete prompts independentes para implementar e validar a jornada inicial de usuários do Cortex. O destino é um desenvolvedor que instala o app, configura e autentica a conta, conecta um projeto e conclui uma primeira tarefa com revisão.

## Ordem de execução

Execute as sessões na ordem numerada, em agentes de programação com acesso ao checkout do Cortex:

1. `01-first-run-onboarding.md` — entrada, tutorial, preferências e entrevista curta.
2. `02-authentication-oauth.md` — sessão e identidade; dependência direta da primeira execução.
3. `03-environment-detection.md` — diagnóstico de CLIs, runtimes e dependências.
4. `04-project-intelligence.md` — projeto, instruções controladas e contexto dos agentes.
5. `05-guided-first-task.md` — primeira execução orquestrada e revisão do resultado.
6. `06-github-integration.md` — conexão opcional do provedor GitHub e fluxo de repositório.
7. `07-beta-readiness.md` — hardening e validação da jornada completa para beta.

Cada prompt pode ser enviado isoladamente. O agente deve reler seu escopo, verificar o que já existe e adaptar a implementação ao estado atual. Sessões anteriores são dependências conceituais, não autorização para recriar serviços existentes. Registre no relatório os contratos e decisões necessários à próxima sessão.

## Diagnóstico do checkout

O checkout do Cortex não estava disponível neste ambiente de empacotamento e a consulta ao repositório GitHub retornou 404. Portanto, este pacote não afirma que os recursos estejam ausentes, nem descreve o estado atual do código. A primeira etapa de cada sessão exige inspecionar o checkout efetivamente fornecido ao agente. Os prompts assumem somente os limites arquiteturais conhecidos: workspace Rust com camadas de domínio/aplicação/infraestrutura e adaptadores de runtime, `cortex-mcp`, `cortex-bootstrap` e interface desktop React/Tauri. Confirme ou corrija essa estrutura no repositório antes de propor mudanças.

## Contrato comum e critérios globais

- Inspecione instruções do repositório (`AGENTS.md`, `CLAUDE.md` e equivalentes), documentação, planejamento, árvore, estado Git, fluxos existentes, testes e configurações relevantes antes de alterar arquivos.
- Reutilize serviços, componentes, modelos, migrações, adaptadores e configuração já existentes. Não duplique autenticação, persistência, detecção ou integração.
- Preserve a orquestração existente e seus contratos: domínio `Orchestrator` dono das transições de Task; Application dona de I/O de processo/runtime; entidades Agent, Task, Execution, sessão Runtime e processo com responsabilidades distintas; recuperação idempotente, filas/concorrência limitadas e conclusão baseada em evidências.
- Preserve compatibilidade com Claude Code, Codex, OpenCode e demais CLIs suportadas, o roteamento automático KEV-4B e o sistema existente de permissões/aprovações. Não contorne aprovações ou eleve permissões silenciosamente.
- Segredos nunca podem aparecer em logs, telemetria, UI, URLs, erros, arquivos versionados ou relatórios. Use OAuth e permissões mínimas quando aplicável.
- Não faça mudanças destrutivas, nem introduza dependências sem necessidade demonstrada. Preserve identidade visual e padrões atuais do Cortex.
- Implemente a funcionalidade desta sessão. Atualize ou crie testes proporcionais para os comportamentos alterados. Não reporte teste que não foi executado; identifique claramente limitações e bloqueios.
- Não expanda o escopo para completar itens opcionais de sessões posteriores. Não interrompa o trabalho para entregar apenas uma análise ou plano: avance até implementação, testes e validação, salvo bloqueio externo real.

## Critérios globais de conclusão

- O fluxo da sessão funciona com a arquitetura, persistência e padrões de interface atuais, inclusive em estados vazios, cancelamento e erro pertinentes.
- Testes relevantes cobrem caminhos de sucesso, falha e segurança; os comandos e resultados reais estão registrados.
- Nenhum segredo, permissão indevida, duplicação de serviço ou regressão conhecida foi introduzido.
- O relatório final lista arquivos alterados, comportamento entregue, testes executados e resultados, decisões arquiteturais, limitações/bloqueios e handoff para a próxima sessão.

## Uso

Abra o checkout do Cortex no agente escolhido, envie o conteúdo integral do prompt da sessão e peça que trabalhe nesse checkout. O prompt tem instruções, escopo, critérios e formato de relatório próprios; não depende de contexto desta conversa.

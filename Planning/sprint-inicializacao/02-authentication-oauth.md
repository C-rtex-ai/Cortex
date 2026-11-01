# Sessão 02 — Authentication & OAuth

## Contexto e objetivo

Implemente ou complete identidade e autenticação do Cortex com Google OAuth e GitHub OAuth, sessão segura e gestão do perfil/contas vinculadas. Login pelo GitHub e acesso a repositórios GitHub são capacidades distintas: autenticar a pessoa não concede nem configura integração de repositório.

## Diagnóstico inicial obrigatório

Leia instruções do repositório, examine estado Git e planejamento. Localize autenticação atual, provedor/servidor OAuth, callback e deep links, armazenamento de sessão, perfil, contas vinculadas, configuração de secrets, políticas de conteúdo e testes. Trace início/fim de sessão e erros antes de escolher arquitetura. Verifique os escopos e capacidades já aprovados; não crie segundo serviço de autenticação nem duplique perfil.

## Escopo funcional

- Entrar e sair com Google e GitHub; retorno seguro ao app e erros compreensíveis, inclusive cancelamento e provedor indisponível.
- Sessão persistente conforme padrões existentes, expiração/renovação quando suportada e encerramento/revogação previsível.
- Perfil com dados estritamente necessários e origem clara; sincronização sem sobrescrever preferências locais.
- Vincular/desvincular provedores de forma autenticada, com confirmação contra account takeover, tratamento de colisões e proteção contra remover o último método utilizável.
- Separar visual e tecnicamente estado “GitHub usado para login” do estado “GitHub habilitado para repositórios”. Solicitar autorização para repositórios em fluxo específico de integração (sessão 06).
- Exibir estados de autenticação em onboarding e configurações sem exigir login para recursos locais, salvo requisito comprovado pela arquitetura.

## Plano de implementação

1. Inventarie os fluxos existentes e identifique provedor de identidade e fonte de verdade da sessão.
2. Escreva matriz de estados para login, callback, vínculo, remoção, expiração e falha.
3. Reutilize ou complete handlers/repos existentes; adicione apenas os escopos OAuth mínimos para identidade e email quando necessários. Não peça acesso a repositórios no login básico.
4. Proteja state/nonce, redirect URI e troca de código conforme o mecanismo atual; imponha allowlist de callbacks e validação contra CSRF/replay.
5. Armazene tokens apenas no cofre seguro/plataforma já usada. Nunca em localStorage, logs, analytics, crash reports, URL, saída de processo ou armazenamento versionado. Se o app não tiver armazenamento seguro, implemente integração mínima adequada à plataforma ou bloqueie a persistência de token com diagnóstico explícito.
6. Implemente UI de autenticação, perfil e provedores vinculados reutilizando padrões visuais/UX; teste cenários completos em ambiente apropriado.

## Requisitos técnicos

- Escopos mínimos por finalidade; login não solicita acesso a repositórios. Não registre token, código OAuth, email pessoal ou payload sensível.
- Tokens curtos e renovação/revogação segundo suporte do provedor. Segredos de cliente nunca devem ser empacotados no aplicativo desktop; use backend autorizado ou fluxo público PKCE adequado ao desenho atual. Não introduza backend substituto sem necessidade e desenho compatível.
- Validar state, nonce, issuer/audience e redirect; rejeitar callbacks fora do fluxo iniciado. Não confiar em identificador/email sem validação do provedor.
- Limpar sessão e credenciais ao sair/desvincular conforme vínculo e política existentes, sem apagar dados locais do projeto.
- Não contornar aprovações do Cortex, executar comandos de agente em nome do usuário ou compartilhar tokens com CLIs.

## Critérios de aceitação

- Google e GitHub completam login/logout com callback validado; cancelamentos e erros recuperáveis têm saída compreensível.
- Sessão e perfil sobrevivem reinício de acordo com a política existente; expiração invalida acesso e permite reautenticar.
- Vincular/desvincular é autenticado, resolve colisões com segurança e impede remoção do último meio válido de acesso.
- Login GitHub não concede escopo de repositório nem marca integração GitHub como conectada.
- Nenhuma credencial aparece em logs, storage inseguro, UI ou bundle. Escopos são mínimos e documentados.
- Testes cobrem callback inválido, state/nonce, expiração, renovação/revogação, colisão e vínculo.

## Testes obrigatórios

- Testes unitários de validação de callback, transições de sessão, policy de escopos e regra de contas vinculadas.
- Testes de integração/UI para login, cancelamento, sessão, vincular/desvincular e erro do provedor; usar mocks que não contenham segredos reais.
- Verifique logs/erros gerados em cenários de falha para garantir redaction. Execute verificações existentes de build/lint/tipos e suíte relevante.
- Se credenciais reais de OAuth não estiverem disponíveis, declare o bloqueio e teste o contrato mockado; nunca invente validação manual.

## Restrições e não objetivos

Não implementar importação/listagem de repositórios, seleção de branches ou Pull Requests. Não embutir client secret, ampliar escopos “por conveniência”, criar identidade paralela nem tornar login obrigatório para tarefas locais sem requisito arquitetural. Preserve orquestração, KEV-4B, permissões/aprovações e suporte às CLIs.

## Relatório final

Informe arquivos modificados; fluxos implementados e escopos OAuth exatos; mecanismo de sessão/cofre utilizado; testes executados e resultados; cenários que dependem de credenciais/configuração externa; decisões e bloqueios; handoff à sessão 06 separando claramente identidade GitHub da autorização de repositórios.

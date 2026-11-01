# Sessão 06 — GitHub Integration

## Contexto e objetivo

Ofereça conexão opcional do Cortex a repositórios GitHub para importar/selecionar repositório e branch e inspecionar status/diffs/histórico local. “Login com GitHub” é identidade OAuth; esta integração é autorização distinta, solicitada apenas quando o usuário ativa uma capacidade GitHub. Implemente capacidades proporcionais e preparatórias, sem criar escopo de produto desnecessário.

## Diagnóstico inicial obrigatório

Leia instruções, planejamento e estado Git. Inspecione autenticação GitHub, contas vinculadas, scopes existentes, serviços de repositório, APIs Git locais, seleção de projeto, storage seguro, permissões e fluxo de diff. Confirme que login básico não possui permissão a repositórios. Veja sessões 02/04/05 no checkout real. Reutilize o cliente/serviço existente, se houver; diferencie repositório local de autorização remota.

## Escopo funcional

- Conectar/desconectar GitHub para acesso a repositórios com autorização explícita e escopos mínimos para as ações efetivamente implementadas.
- Listar e importar/selecionar repositórios acessíveis; permitir seleção de branch e fluxo de clone apenas se já houver infraestrutura segura para isso. Não clonar por comportamento implícito.
- Exibir estado de repositório e branch, alterações locais, commits recentes e diffs locais com leitura autorizada.
- Preparar ações futuras de commit/PR por dados e UI somente quando isso evita acoplamento; não implementar ações de escrita em GitHub nesta sessão sem demanda essencial ao fluxo já existente.
- Tratar sem conexão, repo privado sem acesso, branch removida, conflito offline/rate limit e token expirado com saída compreensível e retry explícito.

## Plano de implementação

1. Trace autorização GitHub versus login e inventarie APIs locais/remotas já disponíveis.
2. Defina matriz de capacidades e escopos por ação; solicite autorização no ponto de uso e mostre quais permissões serão dadas.
3. Reutilize sessão OAuth/armazenamento seguro e cliente Git existente. Para clone/import remoto, confirmar destino, espaço e ação antes de gravar.
4. Construa lista, branch e status/diff com paginação/limites e tratamento de rede.
5. Garanta que diffs respeitem limites, paths autorizados e redaction de segredos.
6. Teste acesso público/privado, permissões insuficientes, desconexão, branches, conflitos e credenciais expiradas.

## Requisitos técnicos

- Escopos GitHub mínimos para leitura do conjunto de repositórios escolhido; se o provedor exigir permissões granulares, explicar e preferir seleção de repositórios. Escrita só mediante ação futura explícita e autorização separada.
- Nunca persistir token fora do cofre seguro existente ou transportá-lo via URL/log/processo. Remoção de integração revoga/limpa credencial remota sem apagar checkout local.
- API remota não é fonte de verdade de status local; Git local fornece estado de working tree. Distinguir branch local/remota e não ocultar alterações não commitadas.
- Operações de clone/fetch/listagem têm limites, cancelamento, timeout e erros tipados. Nenhuma ação de escrita silenciosa.
- Diff pode conter segredo: aplicar redaction/política existente, limitar tamanho e evitar envio ao modelo até autorização contextual.
- Respeitar permission/approval system, isolamento de projeto, protocolos e adapters suportados.

## Critérios de aceitação

- Login GitHub sem integração continua válido; integração remota precisa de autorização separada e reversível.
- Repositórios acessíveis podem ser localizados e escolhidos; branch/status correspondem às fontes apropriadas.
- Histórico/diff mostram mudança local com limites e sem gravar/commitar conteúdo.
- Falhas offline, falta de escopo, limites de API e expiração são informativas e recuperáveis.
- Tokens são protegidos, autorização é mínima, nenhuma escrita remota ocorre implicitamente.
- Testes confirmam separação login/integração, seleção de repo/branch, status e redaction.

## Testes obrigatórios

- Testes unitários de capacidades/scopes e distinção de sessão de login versus integração de repo.
- Testes de contrato com API GitHub mockada para paginação, rate limit, repo privado e branch inexistente; sem tokens reais.
- Testes de integração de status/diff Git local para limpo/sujo, rename/deletion e diff grande/contendo segredo.
- Teste de desconexão e reautorização. Execute verificações existentes de build/lint/tipos e suíte pertinente.

## Restrições e não objetivos

Não implementar pipeline amplo de Pull Requests, comentários, revisão hospedada, CI ou automação de commits. Não misturar autenticação com autorização de repositório. Não adicionar dependência de GitHub SDK se APIs/cliente existentes bastam. Não criar clone inseguro, commit/push automático ou permissões de escrita sem confirmação em fluxo específico.

## Relatório final

Informe arquivos modificados; fluxos remotos e locais entregues; scopes/permissões exatos; como login difere de integração; testes executados e resultados; ações explicitamente fora do escopo; decisões/bloqueios; handoff para beta readiness.

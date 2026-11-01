# S14 · Dia 4 — Corrigir, integrar ou retirar funcionalidades incompletas

## Objetivo

Resolver os defeitos e lacunas confirmados na auditoria: uma capacidade só pode aparecer como disponível se seu fluxo real funcionar. Priorize Context, Resources, Events, Tools, Runtimes, Approvals e MCP conforme evidências e orçamento da sprint.

## Instruções

1. Inspecione instruções do repositório, estado Git, auditoria do Dia 1, decisões dos Dias 2–3 e implementação atual. Reconfirme cada achado antes de agir; preserve alterações preexistentes.
2. Para cada área, escolha e registre uma ação segura: corrigir e integrar; retirar da navegação/UI com compatibilidade preservada; ou manter explicitamente indisponível com motivo e próximo passo. Não deixe um botão aparentemente ativo falhar sem explicação.
3. Context e Resources: confirme se possuem contratos e consumidores reais; implemente o caminho mínimo completo ou retire sua exposição sem apagar dados ou APIs usados. Events: integre à Activity com estados úteis e limites existentes. Tools: integre em Extensions preservando execução e segurança. Runtimes: integre em Settings sem interromper seleção/configuração já suportadas. Approvals: reduza passos mantendo decisão e permissão explícitas. MCP: melhore visualização/gerenciamento/conexão apenas sobre capacidades existentes; não crie novas integrações.
4. Siga as fronteiras da arquitetura e a propriedade atual de estado, erros, I/O, autorização e telemetria. Evite atalhos de UI que contornem o Core ou autorização; preserve redaction e tratamento de falhas existentes.
5. Toda remoção deve verificar referências, armazenamento, CLI/API, deep links e instalações existentes. Prefira desativação/migração reversível; não remova dados nem contratos públicos sem necessidade comprovada e compatibilidade documentada.
6. Não adicione modelos, integrações ou módulos. Preserve execução/orquestração, compatibilidade de CLIs, roteamento automático KEV-4B e permissões. Execute testes direcionados existentes e acrescente cobertura somente onde o padrão do projeto exigir para corrigir o fluxo.

## Critérios de aceitação

- Cada área alvo tem estado verificável e decisão documentada; nenhuma ação de interface promete sucesso sem operação correspondente.
- Correções funcionam no fluxo real, e áreas retiradas/inativas não quebram referências nem escondem perda de dados.
- Approvals e permissões mantêm controle explícito do usuário; ferramentas e MCP mantêm limites de segurança existentes.
- Compatibilidade de CLI, KEV-4B e orquestração foi verificada com testes ou evidência apropriada.

## Entrega e handoff

Por área, informe ação, evidência e limitações. Liste arquivos, testes/verificações e resultados, migrações/compatibilidade, riscos e bloqueios. Atualize o estado real para o Dia 5, sem declarar concluído o que não foi testado.


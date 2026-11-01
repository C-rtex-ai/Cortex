# S14 · Dia 6 — Regressão, UX e estabilidade

## Objetivo

Fechar a sprint verificando a nova navegação, as funcionalidades tocadas e o fluxo principal; corrigir regressões encontradas e deixar evidência precisa sobre compatibilidade, UX e estabilidade.

## Instruções

1. Inspecione instruções do repositório, estado Git e entregas dos Dias 1–5. Confirme o diff completo da sprint e os scripts/testes oficiais antes de validar. Preserve alterações alheias.
2. Execute a suíte de testes pertinente e os verificadores recomendados pelo repositório. Faça validação manual/local dos cinco grupos, rotas/deep links, estados vazios/erro/carregamento, permissões e do fluxo projeto → tarefa → agente/auto → execução → revisão. Não reporte sucesso sem evidência.
3. Verifique explicitamente Agents/Tasks, Processes/Events, Approvals/Permissions, MCP/Tools/Skills/Behaviors/Hooks e Runtimes/Resources/Models/Account conforme capacidades existentes. Confirme compatibilidade com CLIs já suportadas e roteamento automático KEV-4B; não altere benchmark ou roteador apenas para a validação passar.
4. Avalie se a navegação reduz a complexidade e se os nomes, estados e próximos passos são compreensíveis sem termos internos desnecessários. Procure áreas que pareçam ativas sem funcionar, caminhos mortos, erros silenciosos, duplicação e regressões visuais. Corrija defeitos pequenos de escopo; se a correção for estrutural, reporte e deixe a sprint explicitamente incompleta.
5. Confira segurança e estabilidade: permissões continuam aplicadas nos destinos, cancelamento/erro não cria falso sucesso, estados não ficam presos, dados/configurações não são perdidos e remoções não quebram consumidores. Não executar ações destrutivas em dados reais.
6. Não adicione integrações, modelos ou módulos. Não enfraqueça testes, permissões ou critérios para declarar aprovação.

## Critérios de aceitação

- Testes e verificações foram executados e reportados com comandos/escopo e resultado real; falhas permanecem explicitadas.
- Os cinco grupos de navegação e o fluxo ponta a ponta foram exercitados nos estados suportados.
- Nenhuma funcionalidade é apresentada como pronta quando sua operação não foi confirmada.
- Compatibilidade CLI, KEV-4B, orquestração e permissões foi mantida e verificada com evidências apropriadas.
- Defeitos bloqueadores foram corrigidos ou a conclusão da sprint foi marcada como bloqueada/incompleta com responsável/causa e evidência.

## Entrega final

Informe arquivos alterados, verificações/testes e resultados, fluxos exercitados, regressões corrigidas, falhas conhecidas, riscos e bloqueios. Declare a sprint concluída somente se todos os critérios forem sustentados por evidência; não fabrique aprovações ou resultados.


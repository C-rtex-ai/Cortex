# Sessão 07 — Beta Readiness

## Contexto e objetivo

Prepare a jornada de instalação e primeira tarefa do Cortex para os primeiros usuários: tornar erros compreensíveis, preservar diagnósticos seguros, recuperar falhas, proteger credenciais, validar instalação limpa e compatibilidade Windows, documentar início rápido e permitir feedback dentro do app. Implemente correções reais proporcionais; não entregue somente auditoria.

## Diagnóstico inicial obrigatório

Leia todas as instruções locais, planejamento e estado Git. Trace jornadas implementadas nas sessões 01–06 e identifique instaladores/empacotamento, inicialização, migrations, logs/crash reporting, redaction, recuperação do estado de tarefas, suporte Windows, documentação e UI de feedback. Examine os testes existentes e o mecanismo de CI/release. Crie uma lista curta priorizada por impacto e evidência; corrija os bloqueios mais importantes dentro do escopo sem refatoração ampla.

## Escopo funcional

- Tratar falhas recuperáveis da jornada inicial: mensagem que explica problema, impacto e próxima ação; opção de retry/cancelar quando seguro.
- Diagnóstico acessível a usuário/ suporte com logs úteis, redigidos e exportáveis apenas por ação explícita. Não incluir tokens, conteúdo confidencial ou variáveis de ambiente.
- Recuperar estado após falha/reinício sem duplicar execuções; distinguir sucesso, pausa, cancelamento, erro e estado desconhecido.
- Verificar proteção de credenciais e redaction end-to-end em autenticação, integração GitHub, processos, eventos, logs e traces.
- Validar instalação limpa/upgrade e configuração mínima sem exigir ferramentas internas de desenvolvedor. Documentar plataformas suportadas, pré-requisitos, setup e caminhos comuns de recuperação.
- Implementar compatibilidade Windows na UI, paths/processos, instalação e permissões relevantes à jornada beta.
- Adicionar caminho de feedback in-app com consentimento e payload mínimo usando canal já existente. Se não há backend/canal, entregar captura local ou link/manual claro sem criar telemetria/integrador não autorizado.

## Plano de implementação

1. Reproduza cada falha priorizada com teste, log seguro ou passo de reprodução; evite correções especulativas.
2. Inspecione handling central de erros, logging/redaction, persistência/recovery e instaladores; use seus mecanismos atuais.
3. Corrija os bloqueios de maior prioridade com mudanças localizadas e testes de regressão.
4. Faça uma matriz de primeira instalação, upgrade, usuário sem CLI, OAuth cancelado, projeto inválido, runtime falhando, aprovação, cancelamento e retomada.
5. Rode checklist de Windows e testes de instalação que existam; registre limitações caso não haja ambiente/artefato para um cenário.
6. Atualize documentação inicial e feedback; valide links/comandos/nomes em relação ao produto real.

## Requisitos técnicos

- Nunca registrar tokens, códigos OAuth, cookies, chaves, `.env`, conteúdo integral de prompt/projeto ou dados pessoais sem necessidade explícita. Redaction antes de serializar logs.
- Logs devem incluir código de erro/correlação e contexto operacional mínimo; não converter falha em sucesso nem suprimir erro útil.
- Recovery deve ser idempotente e respeitar estados e propriedade atuais; ações irrecuperáveis ficam explícitas e exigem escolha apropriada do usuário.
- Windows: caminhos Unicode/espaço, diferenças PATH, executable suffix, permissões, shell/processo filho, encerramento e empacotamento. Não inferir que build Linux valida Windows.
- Feedback pede consentimento, pré-visualiza conteúdo e não envia logs/projeto por padrão. Não introduzir serviço terceiro sem infraestrutura/configuração já autorizada.
- Preservar identidade visual, permissões/aprovações, KEV-4B, orquestração e CLIs suportadas.

## Critérios de aceitação

- Erros nos fluxos principais explicam recuperação sem expor segredo e incluem detalhes diagnósticos úteis.
- Usuário pode obter/exportar diagnóstico com ação explícita e redaction verificada.
- Reinício e recovery não iniciam tarefa duplicada nem marcam conclusão sem evidência.
- Setup novo e upgrade têm procedimento documentado/testado; limitações reais estão declaradas.
- Testes ou execução documentada comprovam caminhos Windows relevantes, incluindo paths com Unicode/espaço.
- Feedback tem consentimento e transmissão mínima, ou fallback manual funcionando.
- Não há segredo em logs/traces/relatórios, nem dependência desnecessária, alteração destrutiva ou regressão na jornada.

## Testes obrigatórios

- Testes de redaction com padrões de token/code/email/path secreto e logs de erro de cada integração.
- Testes de recovery após encerramento abrupto, ação repetida e erro persistente nos seams existentes.
- Testes de onboarding → ambiente → projeto → primeira tarefa → revisão incluindo falhas/cancelamento/aprovação.
- Teste de instalação limpa/upgrade nos alvos suportados quando houver artefatos e runner; no mínimo, validação dos comandos de pacote documentados. Declare o que não foi possível exercitar.
- Verificações Windows para path quoting/Unicode, resolução de processos e shutdown; execute formatador/lint/build e suíte relevante existentes.

## Restrições e não objetivos

Não fazer reescrita arquitetural, novo sistema de analytics, crash-reporting terceirizado ou feedback remoto sem infraestrutura autorizada. Não remover verificações de segurança, approvals ou recursos de CLI para evitar falhas. Não afirmar compatibilidade/plena instalação sem execução correspondente. Não ampliar escopo para recursos de colaboração ou GitHub write/PR.

## Relatório final

Informe arquivos modificados; bloqueios priorizados e correções; resultados por cenário de instalação e jornada; testes/comandos e resultados reais; verificações Windows; política/pontos de redaction; documentação/feedback entregues; limitações e riscos restantes. Identifique claramente qualquer cenário não exercitado e não apresente sucesso hipotético como validado.

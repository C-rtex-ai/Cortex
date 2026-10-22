# Instruções comuns — Sprint Cortex

Você está implementando uma única sessão da sprint no repositório Cortex. Siga o prompt individual recebido junto deste arquivo.

## Antes de editar

1. Leia `CLAUDE.md`, instruções `AGENTS.md` relevantes, o prompt e apenas as seções citadas de `Planning/Plan.md`, `Planning/TODO.md` e ADRs.
2. Confira `git status --short`, branch/HEAD e o registro das sessões 01–04. Preserve mudanças não relacionadas, histórico concluído e qualquer arquivo que não entenda. Não resete, apague, faça stash ou sobrescreva trabalho existente.
3. Inspecione os símbolos, contratos, testes e padrões atuais antes de escolher os arquivos. Código atual prevalece sobre este pacote se houver divergência; adapte o prompt à realidade e documente-a.
4. Faça apenas a sessão atribuída. Não adiante a seguinte e não substitua funcionalidade concluída.

## Implementação

- Entregue código executável e testes integrados à sessão. Não crie uma sessão ou commit apenas para “validar”.
- Preserve as fronteiras: domínio decide transições; aplicação coordena I/O; infraestrutura persiste/processa; adapters traduzem protocolos; MCP/Tauri são superfícies finas.
- Não mantenha locks de estado do Core enquanto chama runtime, executa processo, aguarda I/O ou notifica UI.
- Prefira tipos e portas existentes. Evite dependências novas, estados duplicados e flags de compatibilidade que escondem divergência.
- Pense em duplicação de eventos, concorrência, falha parcial, startup/shutdown, timeout, cancelamento, reinício e liberação de recursos no escopo afetado.
- Não use LLM para decidir estado de execução ou permissão. Não confie em texto do agente como comando ou autorização.
- Não faça execução de modelo real em teste automatizado. Respeite integralmente o limite D-09 do TODO.

## Testes e conclusão

- Adicione regressão que falhe antes da correção/feature e cubra ao menos os critérios listados no prompt da sessão.
- Rode primeiro os testes focados; amplie para os crates/UI afetados e checks de workspace cabíveis. Não altere testes para esconder falha.
- Não declare checks que não rodaram. Diferencie falha de código, ambiente e dependência externa.
- Atualize o TODO/ADR somente no trecho da sessão e registre evidência real. Não edite Plan ou sessões anteriores sem necessidade direta e justificada.
- Faça revisão de diff e `git diff --check`. Não faça commit/push salvo se as instruções vigentes do repositório e do usuário exigirem.

## Handoff obrigatório

Na resposta final, informe em poucas linhas: resultado funcional, arquivos principais, testes e resultado exato, limitações, decisão registrada e a próxima sessão. A próxima sessão só começa após este handoff.

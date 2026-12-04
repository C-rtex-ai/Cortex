# ADR 0045 — Funcionalidades incompletas: decisão por área (S14, Dia 4)

- **Status:** aceito (2026-11-20, implementado na UI do desktop; Linear WIT-38). Events: a primeira versão deste ADR a mantinha fora;
  o usuário pediu a página no mesmo dia e ela foi criada nos limites descritos abaixo (revisa a decisão A2 do ADR 0044).
- **Contexto:** o prompt do Dia 4 parte de sete áreas (Context, Resources, Events, Tools, Runtimes, Approvals, MCP) que "aparecem como
  disponíveis" sem fluxo real. A auditoria do Dia 1 e o ADR 0044 já mostraram que quatro delas (Context, Resources, Events, Tools) não
  têm página, comando nem dado na janela desde o WIT-25: não há o que "corrigir", só o que **não prometer**. As outras três existem e
  tinham lacunas pontuais. A regra do dia: uma capacidade só aparece se o fluxo real funciona; senão fica fora, com motivo e próximo passo.
- **Escopo do código:** só a UI do desktop. Nenhum comando IPC, crate Rust, CLI, roteamento KEV-4B, orquestração ou armazenamento mudou.
  A escolha é deliberada: cada área "retirada" abaixo exigiria um comando novo no Core (módulo novo, fora da sprint).

## Decisão por área

| Área | Estado verificado | Ação | Próximo passo (se houver) |
| --- | --- | --- | --- |
| **Context** | Sem página. O contexto real do projeto (repositório, stack, arquivos de instrução com Include/Exclude) é **Workspace › Projects** (ADR 0039); entre tarefas é `context_handoff` (ADR 0026). Nenhum consumidor de um "gerenciador de contexto". | **Retirada mantida.** Documentação corrigida: `docs/user-guide.md` dizia que remover projeto "está ausente", mas a tela tem **Remove project**. | Gerenciador de contexto é módulo novo: fora da sprint. |
| **Resources** | Sem página. Só existe `resources.max_active_processes` (padrão 6, `config.json`), aplicado por `ProcessSlots`; `ProcessSlots::limit()` e `in_use()` existem no Core, mas nenhum DTO os leva à janela. A UI só mostra o erro `resource.limit_reached`. | **Mantida indisponível.** Mostrar "N de 6" exige campo novo em DTO e comando IPC. | Campo de limite no que `list_processes` devolve, para o cabeçalho de Activity › Processes ("N of 6"). |
| **Events** | Não havia página. O barramento é em memória; `events.rs` encaminha ~40 tipos à janela (`is_forwarded`), que só os usava para reler listas. Não há histórico persistido; o registro em disco é o log (Settings › General › Diagnostics). | **Criada por pedido do usuário: Activity › Events**, só com o que chegou à janela (ver abaixo). Não é histórico e a página diz isso. | Registro persistente de eventos, com redaction, para uma página que sobreviva a recarga e a reinício. |
| **Tools** | Sem página. O servidor MCP oferece 35 tools (`docs/user-guide.md`), mas `crates/cortex-mcp/src/tools.rs` não tem item `pub` de listagem e o host do desktop depende de `cortex-bootstrap`, não de `cortex-mcp`. | **Mantida indisponível.** Listá-las exige comando IPC novo. | Comando somente leitura que devolva o catálogo, exibido como seção "Tools" de Extensions › MCP. Nunca uma página própria. |
| **Runtimes** | Já em **Settings › Runtimes** (Dia 3). `runFix("open-runtimes")`, `guideAction`, CliTour e o redirecionamento da primeira execução apontam para a página; a seleção e a configuração de runtimes não mudaram. | **Verificada, sem alteração.** | Instalação real e estado final do OpenCode seguem sem verificação ao vivo (rede e CLI). |
| **Approvals** | A página só tinha permissões de ferramenta. A decisão de verificação de tarefa existia apenas no botão da linha em Tasks, e o contador de Control não a contava (pendente do Dia 3, ADR 0044 seção 2 e 5). | **Corrigida e integrada** (ver abaixo). | Ligar cada permissão à tarefa que a pediu (hoje só o nome do agente) fica para o Dia 5. |
| **MCP** | Servidor, token de usuário, autorizações e clientes funcionam. Defeitos: **Copy token** e **Regenerate** ficavam ativos com o token desligado, embora o servidor o recuse (`local_token_matches` exige `enabled`; teste `mcp.rs:734` espera `401`); **Refresh** de Behaviours não relê nada. | **Corrigida** (ver abaixo). Interruptor do servidor, porta e trecho de conexão: **mantidos indisponíveis**. | Interruptor e porta exigem comando novo no Core; hoje é `mcp.enabled`/`mcp.port` em `config.json`, com reinício, dito na própria página. |

## O que mudou

1. **Control › Approvals.** Novo grupo "Task verification" entre "Waiting for you" e "Decided": uma linha por tarefa `BLOCKED` com causa
   `verification.*`, com o motivo em palavras, a evidência (`TaskEvidence`) e **Approve, Retry e Cancel**. São os mesmos comandos da linha
   em Tasks (`approve_task`, `retry_task`, `cancel_task`), para a tentativa mostrada. Listar não decide: a tarefa fica na fila até uma
   pessoa escolher. O contador de Control e de Approvals e o "N waiting" do cabeçalho somam permissões e tarefas
   (`approvableTasks` em `taskView.ts`). A página de permissões não mudou.
2. **Extensions › MCP.** Copy token e Regenerate ficam desabilitados com o token desligado, com a razão visível e no `title`. Ligar o
   token habilita os dois. O Core não mudou: `reveal_local_token` segue respondendo (usado pelo teste de ponta a ponta) e o servidor
   segue recusando o token desligado.
3. **Extensions › Behaviours.** Sem botão Refresh: o arquivo é lido ao iniciar e o Core não anuncia mudança, então reler mostra o mesmo.
   Hooks mantém Refresh (relê as execuções recentes, que mudam).
4. **Activity › Events.** Segunda página de Activity. `EventsProvider` assina o mesmo fluxo que os outros providers (`onEvent`) e guarda,
   do momento em que a janela abre, os últimos 200 eventos (`EVENT_LIMIT`), mais novo primeiro. **Só guarda** tipo, instante, correlation id
   e os ids de agente e tarefa: o `payload` não é armazenado, então nada do que ele carrega (texto de tarefa, resumo de comando) chega à
   página. A linha mostra a hora, o que aconteceu em palavras (tipo desconhecido aparece como está), e agente e tarefa por nome quando a
   janela ainda os conhece; Show details dá o tipo e o correlation id. Estados: vazia (diz o que aparece e quando), sem canal (a assinatura
   falhou: aviso e texto próprio), no limite (a nota diz que só os últimos 200 ficam) e Clear (esvazia a lista da janela, nada no Core).
   Não lê o Core, não persiste, não chama IPC novo; recarregar a janela começa vazio. O limite existente é o conjunto encaminhado
   (`is_forwarded`): eventos fora dele, como `agent.starting`, não aparecem.
5. **Documentação.** `docs/user-guide.md` e `docs/reference.md`: seções Approvals e Events, contadores, linhas de MCP, Behaviours e a
   correção de "remover projeto"; `README.md`.

## Compatibilidade e remoções

- **Navegação:** Activity passa a ter duas páginas (a coluna de páginas aparece nela). `PageId` ganha `activity/events`; `navigate`, a rota da
  janela (`v1:activity/events`) e os 12 ids antigos de `Screen` seguem como antes. Uma rota gravada por versão anterior continua válida.
- **Nada foi removido do Core, do IPC, do armazenamento ou da CLI.** O botão Refresh de Behaviours é o único elemento de interface
  retirado; ele não tinha efeito, e `useBehaviours().refresh` continua sendo chamado ao abrir a página e ao trocar de agente.
- **Deep links:** não há (ADR 0044). **Dados e instalações existentes:** nada a migrar; a rota da janela (`cortex.route`) não muda.
- **Reversão:** cada item é um trecho de UI independente; reverter o commit devolve o estado anterior sem efeito em dados.

## Segurança

- Rotas e contadores não carregam ação. Nenhuma decisão ocorre ao abrir Approvals; Approve, Retry e Cancel são cliques explícitos, cada
  um uma chamada ao mesmo comando do Core de antes. A UI não ganhou caminho que contorne o Core nem a autorização.
- O token de usuário continua desligado por padrão (SEC-002), selado em disco e entregue só pelo botão Copy; agora o botão só existe
  habilitado quando o servidor aceitaria o token.
- Events não guarda `payload` por construção (o tipo `RecordedEvent` não tem o campo) e há um teste que emite texto sensível e confere que
  ele não aparece. Clear e o recarregamento da janela apagam a lista.
- Nenhum modelo, integração ou módulo foi adicionado. Roteamento KEV-4B e orquestração não foram tocados.

## Itens do Dia 3 que não entram

- **`PageState` comum (loading/empty/blocked/error):** descartado do contrato. Cada página já trata seus estados, e um tipo comum não
  teria consumidor além de reescrever páginas que funcionam.
- **"Connect a project first" em Tasks:** passa ao Dia 5, que trata a escolha de projeto como passo do fluxo principal.
- **Colunas de projeto e agente e filtro em Tasks; palavra única de estado do objetivo; os 3 testes de `agentCardResize`:** Dia 5 e Dia 6.

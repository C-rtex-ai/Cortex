# S14 · Dia 6 — Relatório: regressão, UX e estabilidade

Data: 2026-11-20 · Branch base: `feat/s14-d5-main-flow` (HEAD `9dd2f28`) · Linear: não atualizado (ver §7).

## 1. Veredito

A sprint **não é declarada concluída**. Nenhum defeito bloqueador de código foi encontrado nem corrigido além do teste desatualizado (§4). Faltam evidências que dependem de ambiente e credenciais (Codex, OpenCode, KEV-4B, tarefa digitada em agente Terminal, verificação `PASSED`, worktree com `integrate_task`), e há três residuais de UX que são decisões de produto ou de layout (§6).

## 2. Estado Git e diff da sprint

- Commits da sprint: `8c5aec9` (D3, navegação em cinco áreas), `85a4d00` (D4, funcionalidades incompletas), `9dd2f28` (D5, fluxo principal). D1 e D2 geraram só relatórios.
- Base: `dc7b8ea`. Diff `dc7b8ea..HEAD` restrito a `apps/desktop/ui/src`, `docs` e `Planning`: 77 arquivos, +3580 / −721.
- Sem alteração em `crates/`, `apps/desktop/src-tauri/`, `Cargo.toml`, `Cargo.lock` nem `apps/desktop/ui/package.json`.
- Sem alteração em `api/`, `runtimes.ts` e `state/`, exceto o `EventsProvider.tsx` novo (página Events).
- Árvore suja que não é desta sprint, preservada e não tocada: `graft/`, `graphify-out/`, `Planning/sprint-simplificação/evidence-d1/`, `recovery-wip-2026-11-18*`, `apps/landing/ai-search-prompts.txt`.

## 3. Verificações executadas

| Comando | Escopo | Resultado |
| --- | --- | --- |
| `npx vitest run` (`apps/desktop/ui`), antes | 69 arquivos | 1158 passam, **3 falham** (`agentCardResize.test.tsx`) |
| `npx vitest run` (`apps/desktop/ui`), depois | 69 arquivos | **1160 passam, 0 falham** |
| `npx vitest run src/test/agentCardResize.test.tsx` | 2 testes | 2 passam |
| `npx tsc --noEmit` (`apps/desktop/ui`) | tipos da UI | limpo |
| `npm run build` (`apps/desktop/ui`) | `tsc --noEmit` + `vite build` | ok |
| `npm run check` (`apps/docs`) | 7 páginas, 426 referências locais, 136 entradas de busca | ok |

Não executado: suíte Rust. A sprint não alterou Rust, então a suíte não tem diff a provar. `graphify update` não foi rodado porque `graphify-out/` tem alterações do usuário.

## 4. Validação no navegador (harness temporário, removido)

Foi criado um harness temporário (`preview-d6.html` e `src/previewD6.tsx`, com `FakeCore`), servido pelo `desktop-ui` na porta 5180. Os dois arquivos e o servidor foram removidos ao fim.

- **Cinco áreas, 16 páginas:** todas renderizam, com título e conteúdo corretos. Nenhum erro de console capturado.
- **Rotas:** `v1:settings/models` sobrevive a reload. Uma rota ilegível (`v9:…`) cai em Agents e é regravada como `v1:workspace/agents`. Uma rota válida (`v1:control/permissions`) restaura a página.
- **Estados:** Agents vazio mostra o checklist de três passos. Tasks vazio mostra "No tasks yet. Create one with New task." Approvals com pendência mostra o aviso; após **Allow**, vai para "Decided · allowed · by you" e o contador da área Control zera.
- **Nova tarefa:** o diálogo mostra projeto, título, descrição e agente (Automatic ou um agente). Sem agente pronto: "No agent of this project can take tasks yet: it will wait until you add and start one." "Create task" fica desabilitado sem título. Criada a tarefa, a linha aparece com status `CREATED`. O `FakeCore` não despacha tarefas.
- **Largura mínima 800×500:** sem overflow de página; sidebar recolhida em ícones. Ver §6, item 2, para a tabela de Tasks.
- **Cobertura jsdom:** `mainFlow` (12 testes), `navigation`, `approvals`, `yolo`, `policies`, `settings`, `agentGrid`, `pageNav`, `events`.
- **Fluxo ponta a ponta real** (projeto → tarefa → agente → execução → revisão, cancelamento e queda do runtime) **não foi repetido** em D6, por dois motivos. Usa modelo pago, que não foi autorizado nesta sessão. Além disso, D6 não alterou código de app, então a prova real do D5 (app de build `target/e2e`, Claude Code `haiku`, commit `9dd2f28`) continua válida. Ver `Planning/sprint-simplificação/S14-D5-relatorio.md` §2.

## 5. Correção feita

**`apps/desktop/ui/src/test/agentCardResize.test.tsx`** (3 falhas desde antes do Dia 1; D1 §4 já as classificou como teste desatualizado).

- Os três testes procuravam o botão "Resize alpha", redimensionamento por teclado, tamanho por agente em `localStorage`, `span` e reset por duplo clique. Nada disso existe mais: `4c4394a` trocou o canto de resize por um `div aria-hidden` só com ponteiro, e o comentário de `AgentCard.tsx` manda o teclado para Settings.
- Substituídos por dois testes do contrato atual:
  1. Arrastar além da faixa para em 800×800, e depois em 280×220, salvando em `preferences` (`card_width`, `card_height`).
  2. Um tamanho por agente salvo no formato antigo é ignorado; todos os cards têm a mesma altura e não há `span`.
- O dimensionamento e o salvamento por arrasto já estavam cobertos em `agentGrid.test.tsx` (linhas 186–210). O teste novo acrescenta o clamp.
- Contagem: 1161 → 1160 (3 removidos, 2 adicionados). Isto é troca de testes de um comportamento removido, não enfraquecimento de critério de permissão ou segurança. Se o usuário quiser o resize por teclado de volta, é mudança de produto e deve ser tratada à parte.

## 6. Riscos e pendências

1. **Acessibilidade do resize:** o canto de resize só responde a ponteiro. O teclado altera o tamanho apenas em Settings › General (Card width / Card height). Decisão de produto de `4c4394a`, não de D6.
2. **Tabela de Tasks:** abaixo de ~1500 px há rolagem horizontal. A 800 px a coluna Actions (Approve / Retry / Cancel na linha) fica fora da vista. Já existia; D5 aumentou a coluna em 60 px. Corrigir exige layout responsivo, portanto é estrutural. Approvals mantém Allow / Deny.
3. **Rótulos internos:** a tabela de Tasks mostra `CREATED`, `READY`, `RUNNING`, `BLOCKED` e `0 · automatic`. Trocar o texto afeta várias telas; não foi feito.
4. **Tarefa criada por MCP** com `model` para agente Terminal continua com a mensagem crua do Core (`runtime claude-code does not declare model_switching`). Só o diálogo foi corrigido (D5 §5).
5. **Não confirmado nesta sprint** (exige ambiente ou credenciais):
   - tarefa digitada em agente Terminal (exige pasta já confiada no Claude Code);
   - verificação `PASSED` (exige `config.json` do projeto);
   - worktree e `integrate_task`;
   - Codex e OpenCode ao vivo;
   - KEV-4B: o perfil não tem router configurado. A UI mostra "none · not configured" e não afirma roteamento ativo;
   - rodada real paga com Claude Code neste Dia 6.
6. **Pós-teste:** a janela mostrou o overlay de carregamento por alguns segundos após reload do harness. Não foi investigado a fundo; não ficou preso.

## 7. Compatibilidade, KEV-4B, orquestração e permissões

- **CLI:** nenhum arquivo de adaptador, `crates/` ou IPC alterado nesta sprint. A lista de runtimes na UI (`runtimes.ts`) e os clientes (`api/`) estão inalterados.
- **KEV-4B:** a lógica de roteamento não mudou. Só a exibição do router foi movida: a seção "Model router" vive em Settings › Models; a chave "Automatic Decisions" continua em Control › Permissions, com o mesmo `saveSettings`.
- **Permissões:** Approvals, YOLO e políticas passam nos testes. "Allow" foi confirmado no navegador: a pendência sai da fila e vai para Decided com origem "by you".
- **Orquestração:** sem alteração de código Rust. Os testes de Tasks, Agents e Processes da UI passam.

## 8. Próximos passos

- Decidir se as verificações vivas (Codex, OpenCode, KEV-4B, Terminal digitado, `PASSED`, worktree) devem ser feitas agora, com custo de modelo e as credenciais que o usuário fornecer.
- Decidir sobre os residuais §6, itens 1–3.
- Linear WIT-39 e um eventual issue de D6 não foram atualizados.

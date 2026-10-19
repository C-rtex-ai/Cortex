# Cortex — TODO (trabalho atual)

> Operacional. Tese, invariantes, estágios e decisões estão em `Plan.md`. Aqui ficam os pacotes de trabalho, a ordem recomendada, o critério de conclusão de cada um e os bloqueios.
> Escolha o pacote de maior valor pelo estado real do repositório, não pela ordem deste arquivo.

## Como usar

1. Antes de editar: `git status --short`. Identifique alterações não relacionadas e preserve-as.
2. Leia o pacote escolhido, as invariantes citadas (Plan §3) e os módulos alvo. Não leia o Plan nem este arquivo inteiros para uma tarefa.
3. Confirme no código qualquer afirmação daqui antes de agir sobre ela.
4. Teste focado primeiro; suíte ampla no fim. Não reexecute suíte cara sem mudança.
5. Marque um pacote como concluído só com evidência registrada na própria entrada (comando, resultado, data).
6. Ao encontrar problema real, aplique Plan §11. "Pertence a outro estágio" não é motivo para deixá-lo.
7. Antes de encerrar: `git diff --check`, revisão do diff, lista de arquivos alterados e registro do que não foi verificado.
8. Ao encerrar, deixe uma linha para o próximo pacote: `Config: Model: [modelo] | Effort: [esforço] | Reason: [motivo]`.

## Snapshot (2026-10-18)

- Linha de base registrada no QA de 2026-10-17 (não reexecutada): Rust 790 passando, UI 409 passando, 0 falhas.
- `Planning/` sem alterações não commitadas. Há alterações em landing, commercial, skills e documentos de produção (D-07).
- Próximo pacote recomendado: **WP-01**.

## Decisões tomadas (2026-10-19)

Decisões completas em Plan §6. Pendentes e sem bloqueio de pacote: D-01 (Claude Code como referência) e D-04 (remoção de agente na UI). Ainda aguardam confirmação.

| # | Decisão | Pacotes desbloqueados | Efeito no trabalho |
| --- | --- | --- | --- |
| D-02 | Aprovada: conclusão de Task exige verificação por evidência | WP-07, WP-08 | Desenho em ADR antes de implementar |
| D-06 | Aprovada: pipeline autônomo suspenso | Execução autônoma liberada só após revisão | Suspensão feita no WP-04 |
| D-07 | Aprovada: commitar `Planning/` e o `.gitignore` (`.cortex/`, `target/`). Landing, vídeo, skills e documentos de produção ficam fora deste ciclo | WP-04, WP-05 | Commits no WP-04. Os outros grupos não são tocados |
| D-09 | Aprovada: execuções reais de até 10 tarefas simples, com Claude Code e OpenCode alternados. Teto por execução | WP-06, WP-08 | Não é Stage D: não valida o segundo runtime |

## Pacotes de trabalho

Cada pacote traz: objetivo, motivo, escopo (dentro e fora), aceite, validação, dependências e configuração.

### WP-01 — Recuperação verificada com processos reais (próximo)

- **Objetivo:** após término abrupto do Cortex com agentes em `READY` ou `BUSY`, o reinício deixa o estado consistente e nenhum processo órfão.
- **Motivo:** a recuperação de boot existe e tem testes unitários (`cortex-application/src/recovery.rs`), mas a validação real cobriu só o encerramento gracioso. É a garantia de confiabilidade que o produto promete.
- **Escopo:** harness que mata o processo do Cortex em pontos definidos, e em um caso também a árvore do runtime. Verificar a reconciliação do Plan §4.3 para Agent, Task e Process. Corrigir divergências encontradas.
  **Fora:** reanexar sessões; retomar saída de agente; novos estados; mudanças de UI.
- **Aceite:**
  - 20 de 20 execuções terminam com estado consistente (I9, I10) e zero processos órfãos.
  - Cada execução registra o ponto de falha, o estado antes e depois, e os processos encontrados.
  - Teste de regressão para cada divergência corrigida.
- **Validação:** testes focados de `cortex-application` (recovery) e `cortex-infrastructure` (processos); harness; roteiro de regressão (Plan §7) no app real ao final.
- **Pré-condição:** `git status` sem alterações não commitadas em `crates/`.
- **Dependências:** nenhuma.
- **Config:** **Model:** Opus 5.5 (`opus`) · **Effort:** high · **Reason:** falhas cruzadas de processo, identidade de PID e reconciliação de estado exigem análise de causa raiz. Correções isoladas podem seguir para Sonnet high.

### WP-02 — Fechamento com processo ativo (F-02)

- **Objetivo:** fechar a janela nunca deixa o processo do Cortex vivo sem janela.
- **Motivo:** defeito P2 aberto (QA 2026-10-17). A causa pode ser comum com WP-01.
- **Escopo:** identificar a causa (logs de `core.draining` e `core.stopped`, handle da janela, thread da UI); corrigir; teste de regressão.
  **Fora:** mudanças de design da janela.
- **Aceite:** 10 de 10 fechamentos nativos, com e sem agente `READY`, terminam em até 5 s, com sequência de drain completa nos logs e zero órfãos.
- **Validação:** teste focado e 10 execuções no app real (fechamento por WM_CLOSE).
- **Dependências:** começar pela investigação; se a causa for a mesma de WP-01, fechar os dois juntos.
- **Config:** **Model:** Sonnet 5.5 (`sonnet`) · **Effort:** high · **Reason:** causa desconhecida, mas em código de ciclo de vida com escopo definido.

### WP-03 — Auditoria de panics e `unsafe` nos caminhos de processo

- **Objetivo:** nenhum `unwrap` ou `expect` no caminho operacional pode derrubar o Core, e cada `unsafe` declara seu invariante.
- **Motivo:** ~670 ocorrências fora de testes (contagem heurística) e ~52 blocos `unsafe` em código que controla processos.
- **Escopo:** `cortex-infrastructure` (`processes`, `pty`, `orphans`, `locator`, `filesystem`, `storage`), `cortex-application/src/recovery.rs` e `cortex-bootstrap`. Converter em erro estruturado (`{code, category, message, cause?, remediation?, correlation_id}`) ou justificar. Comentário de invariante em cada `unsafe`.
  **Fora:** o restante do código; refatoração sem defeito.
- **Aceite:** inventário com contagem antes e depois por arquivo; zero `unwrap`/`expect` sem justificativa nos módulos listados; cada `unsafe` com invariante; teste para cada caminho de erro convertido; nenhum `#[allow]` novo.
- **Validação:** `cargo clippy --workspace --all-targets -- -D warnings`; testes focados.
- **Dependências:** WP-01 (mesmos arquivos; em sequência).
- **Config:** **Model:** Sonnet 5.5 · **Effort:** high · **Reason:** revisar `unsafe` e caminhos de erro exige cuidado, mas o escopo é bem delimitado.

### WP-04 — Alinhar documentação e árvore com o código

- **Objetivo:** README, guia do usuário e referência refletem o estado verificado.
- **Motivo:** divergências conhecidas: 14 contra 15 ferramentas MCP; painéis "inertes" que o commit `f6076cf` mudou; referências a "Sessão N" no README; a afirmação de que não há CI.
- **Escopo:**
  1. Commitar, por assunto, com autorização já dada (D-07): (a) `Planning/Plan.md` e `Planning/TODO.md`; (b) a exclusão de `.cortex/` e `target/` no `.gitignore`. Conferir com `git status` antes e depois.
  2. Suspender o pipeline autônomo (D-06): marcar `Planning/next-session.md` como suspenso no topo, e remover o bloco `hooks` de `.claude/settings.json` (o script `session_commit.py` fica no lugar). Não apagar arquivos.
  3. Alinhar `README.md`, `docs/user-guide.md`, `docs/reference.md`, `docs/development.md`. Confirmar no código cada painel e cada ferramenta MCP antes de editar. Substituir referências a sessões por referências ao Plan §5.
  **Fora:** reescrita da documentação; landing; vídeo; skills; documentos de produção. Esses grupos continuam não commitados e não são tocados.
- **Aceite:** cada afirmação alterada aponta para código ou teste; contagem de ferramentas MCP igual à do código; nenhum "Sessão N" como status em documentação de produto.
- **Validação:** conferência por busca; revisão do diff.
- **Dependências:** nenhuma. D-07 aprovada.
- **Config:** **Model:** Sonnet 5.5 · **Effort:** medium · **Reason:** edição documental com conferência mecânica contra o código.

### WP-05 — Linha de base reproduzível

- **Objetivo:** um conjunto de comandos e um roteiro produzem o mesmo resultado em qualquer revisão.
- **Escopo:** `cargo fmt --all --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --workspace --exclude cortex-desktop`; `cargo test -p cortex-desktop`; em `apps/desktop/ui`, `npm run typecheck` e `npm test`. Registrar resultados, com data e commit, em documento de linha de base. Executar o roteiro de regressão do Plan §7 no app real.
  **Fora:** CI completo (decidir depois, ver candidatos).
- **Aceite:** resultados com data, commit e contagens; falhas pré-existentes listadas por arquivo; nenhum teste desabilitado para passar.
- **Dependências:** WP-04 concluído.
- **Config:** **Model:** Sonnet 5.5 · **Effort:** medium · **Reason:** execução de comandos e registro de resultados, sem decisão de projeto.

### WP-06 — Primeiro turno real com Claude Code

- **Objetivo:** uma Task executada por Claude Code do envio ao resultado, com registro completo.
- **Motivo:** o handshake até `READY` foi verificado, mas nenhum turno com modelo foi registrado. Sem essa linha de base, o Stage B não tem ponto de partida.
- **Escopo:** repositório de teste pequeno, fora deste repositório; uma tarefa simples e de baixo risco (por exemplo, escrever um teste que falta ou corrigir um erro com teste), executada com Claude Code (D-09). Registrar tempo, custo estimado, intervenções, resultado e logs.
  **Fora:** várias tarefas nesta etapa; tarefas complexas; Codex. OpenCode só na alternância aprovada (D-09).
- **Aceite:** execução completa com resultado registrado; custo e tempo anotados; zero processos órfãos ao final; falhas, se houver, classificadas.
- **Validação:** roteiro manual com artefatos (logs, diff, saída).
- **Dependências:** gasto autorizado (D-09). Recomendado depois de WP-01, pelo risco de processo órfão.
- **Config:** **Model:** Sonnet 5.5 · **Effort:** high · **Reason:** envolve processo real, saída estruturada e análise de falhas do runtime.

### WP-07 — Verificação de conclusão por evidência (D-02)

- **Objetivo:** uma Task só vira `COMPLETED` quando a verificação configurada passa, ou quando um humano aprova explicitamente. Caso contrário, fica em estado não concluído com motivo registrado.
- **Motivo:** hoje, o fim de turno com sucesso do agente é a conclusão. É a principal promessa de confiabilidade do produto ainda não implementada.
- **Escopo, fase de desenho (ADR):** onde fica a configuração (por projeto: comando, código de saída esperado, timeout); o que acontece na falha (nova tentativa com a saída da verificação como contexto, ou `BLOCKED`); como a verificação roda (processo sob reserva e owner, I7 e I14); como a saída é redigida (I19).
  **Escopo, fase de implementação (após ADR aprovado):** transição e evento no domínio; aplicação; UI mínima; MCP. Testes de transição válida e inválida, de verificação que falha, e de cancelamento durante a verificação.
  **Fora:** verificação por LLM como juiz; fila de revisão humana; múltiplos comandos por tarefa.
- **Aceite:** ADR aprovado. Em projeto de teste, uma Task cuja verificação falha não vira `COMPLETED`; uma cuja verificação passa vira, com resultado registrado; cancelamento durante a verificação não deixa processo.
- **Validação:** testes focados de domínio e aplicação; uma execução real (repetição de WP-06) com verificação.
- **Dependências:** WP-01 (ciclo de processo confiável); WP-06 (linha de base real); D-02 aprovada.
- **Config:** **Model:** Opus 5.5 · **Effort:** high · **Reason:** muda o contrato de conclusão (I5) e exige decisões de estado e de segurança. A implementação, depois do ADR, pode ser Sonnet 5.5 high.

### WP-08 — Fluxo do Stage B com dez execuções reais

- **Objetivo:** medir o fluxo completo e fechar o Stage B com dados.
- **Escopo:** dez tarefas simples em dois repositórios de teste, alternando Claude Code e OpenCode (D-09). Cenários: sucesso; falha de verificação; retry; cancelamento; reinício do Cortex no meio de uma tarefa.
  **Fora:** tarefas grandes; multiagente.
- **Aceite:** dez execuções com resultado, custo, tempo e intervenções. Critério de sucesso, fixado antes da execução: intervenção manual em no máximo 2 de 10 tarefas, e zero conclusões sem verificação. Zero órfãos. Falhas classificadas.
- **Validação:** roteiro manual com artefatos.
- **Dependências:** WP-03 e WP-07.
- **Config:** **Model:** Sonnet 5.5 · **Effort:** high · **Reason:** execução longa com análise de falhas; as decisões de desenho já foram tomadas.

### WP-09 — Validação com desenvolvedores (Stage C)

- **Objetivo:** dados sobre intervenções, uso recorrente e disposição a pagar.
- **Escopo:** recrutar 8 desenvolvedores Windows que já usam dois ou mais agentes. Cada um faz três tarefas reais na ferramenta atual e três no Cortex, com ordem alternada. Medir tempo, intervenções e resultado. Uso recorrente por 14 dias, com medição local e opt-in. Oferta de pré-venda reembolsável a 50 contatos.
  **Fora:** analytics de terceiros; onboarding elaborado; landing nova.
- **Limiares, fixados antes da coleta:**
  - Preferência: Cortex melhor em tempo ou intervenções em 6 ou mais de 8 participantes. Falha se 3 ou menos.
  - Recorrência: 5 ou mais de 8 usam em 3 ou mais dias por semana na semana 2. Falha se 2 ou menos.
  - Pagamento: 5 ou mais de 50 pagam (10%). Falha se menos de 2 (4%).
- **Aceite:** resultados comparados com os limiares; decisão de estágio registrada no Plan §6.
- **Validação:** registro com dados brutos.
- **Dependências:** WP-01 e WP-06 (confiabilidade mínima antes de pedir a outros que usem); WP-04 (documentação verdadeira).
- **Config:** **Model:** Sonnet 5.5 · **Effort:** medium · **Reason:** instrumentação e análise simples. A decisão é humana.

## Candidatos (sem obrigação; entram com evidência)

Mapeamento das sessões antigas: Plan §5.1.

| Candidato | Gatilho para promover |
| --- | --- |
| Segundo runtime (Codex ou OpenCode) | Stage B e C concluídos com decisão de continuar; escolha por dados |
| Execution Manager como entidade própria | Paralelismo real exigido por usuários |
| Dependências com paralelismo e limites de recursos | Mesmo gatilho do Execution Manager |
| Isolamento por worktree e file ownership | Conflito de arquivos observado em uso real |
| Comunicação entre agentes (Message Bus) | Caso de uso repetido que a delegação simples não resolve |
| Visão tipo Kanban | Estado de Task usado com frequência; sem UI paralela |
| CLI (`cortex`) | Automação recorrente demonstrada |
| Routing entre runtimes | Dois runtimes em uso, com critério de escolha claro |
| Spawning e autonomia | Permissões e quotas verificadas antes |
| Observabilidade e timeline | Diagnóstico de falhas em uso real exigir |
| Integrações (issues, CI) | Demanda explícita |
| CI de testes | Decisão após WP-05 |
| Assinatura de código do instalador | Antes de divulgação pública |
| Auditoria do OAuth remoto (ADR 0010) | Antes de divulgar acesso remoto |

## Referência: concluído

Concluído e verificado conforme §2 do Plan. Registros completos nos ADRs citados.
- Fundação, Agents, controle básico e terminal interativo: ADRs 0001, 0002, 0004 a 0006.
- MCP local e remoto: ADRs 0008 e 0010.
- Runtime adapters: ADR 0009.
- Orquestração básica (Objective, Tasks com tentativas, Agent `BUSY`): ADR 0011.
- Skills globais, hooks e behaviors: ADRs 0014 e 0016.
- Landing (0007), janela sem moldura e instalador (0012), site de documentação (0013).
- Instalador beta e configuração de CLIs: ADR 0015.
- Troca de workspace: ADR 0017.
- F-01, remoção de agente pelo card (QA 2026-10-17): ver D-04 no Plan.

## Próxima configuração

Ao concluir um pacote, deixe a linha de configuração do pacote seguinte.

**Próximo pacote recomendado:** WP-01.

**Config:** Model: Opus 5.5 (`opus`) | Effort: high | Reason: falhas cruzadas de processo e reconciliação de estado exigem análise de causa raiz; as correções isoladas podem seguir para Sonnet high.

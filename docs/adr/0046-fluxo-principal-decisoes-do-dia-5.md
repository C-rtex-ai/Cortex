# ADR 0046 — Fluxo principal: projeto, tarefa, execução e revisão (S14, Dia 5)

- **Status:** aceito (2026-11-20, implementado na UI do desktop; Linear WIT-39).
- **Contexto:** o Dia 5 pede o caminho principal funcionando de ponta a ponta com dados reais. O Dia 1 só o confirmou até "tarefa
  criada e esperando agente"; execução e revisão eram desconhecidas ao vivo. Uma rodada real (Claude Code, `haiku`, pasta descartável,
  autorizada pelo usuário) percorreu projeto → agente → tarefa automática e manual → permissão → verificação → aprovação → revisão,
  além de cancelamento e queda do processo do runtime com nova tentativa. Ela mostrou as lacunas abaixo.
- **Escopo do código:** só a UI do desktop. Nenhum comando IPC, crate Rust, CLI, roteamento KEV-4B, orquestração, permissão ou
  armazenamento mudou. Todas as ações novas chamam comandos que já existiam.

## Decisões

1. **Modelo da tarefa só para quem pode trocar de modelo.** A rodada real criou uma tarefa com `haiku` para um agente em modo
   Terminal (o padrão do New agent). O diálogo ofereceu o campo Model porque olhava só a capacidade do runtime (`model_switching` do
   Claude Code); o Core, porém, não dá essa capacidade a uma sessão Terminal (`declared_by`, ADR 0032), e o roteador excluiu o agente
   para sempre (`routing.capability_missing`). `taskModels` agora exige o modo Structured de todo agente que poderia receber a tarefa.
   Agentes Terminal continuam aceitos (a tarefa é digitada na CLI, ADR 0032). Uma primeira versão deste dia filtrava os agentes
   Terminal e oferecia "Switch to Structured"; foi desfeita antes do commit por contrariar o ADR 0032.
2. **Projeto a partir do New task.** Sem projeto, o diálogo dizia "No project yet. Add an agent first" só no tooltip do botão
   desabilitado. Agora mostra a nota com **Connect folder…**, o mesmo `connect` de Workspace › Projects (seletor nativo +
   `create_project`).
3. **Correções no lugar da espera.** As notas de prontidão do diálogo (Start/Resume o agente, Open Runtimes) viraram o componente
   `ReadinessNotes` e aparecem também sob a linha de uma tarefa `READY`/`CREATED` cuja espera é `waiting.agent_unavailable` ou
   `waiting.no_available_agent` (ex.: o agente caiu e a tentativa voltou para a fila). Outras esperas (dependência, capacidade,
   limites) não ganham botão: iniciar um agente não as resolve.
4. **Revisão antes de aprovar.** A evidência de uma tarefa `BLOCKED` (`TaskEvidence`, inclusive "Agent said", o texto final do turno)
   abre sozinha. Antes ficava num `<details>` fechado cujo resumo dizia só "Verification · not configured", e a aprovação era às cegas.
5. **Worktree só informado.** Tarefa que rodou em worktree diz onde está o resultado (branch e pasta) e que só uma pessoa integra, via
   MCP `integrate_task`; depois da integração, quantos arquivos foram preparados (staged), sem commit. Nenhum comando de integração
   entrou no desktop (escolha do usuário).
6. **Estado real nos avisos.** Um aviso "X waits for your approval" some quando o pedido é decidido em qualquer lugar (linha da tarefa,
   Approvals, YOLO, regra). No Console, um objetivo `RUNNING` sem tarefa rodando diz "No task is running: N waiting to start, M waiting
   for your decision".
7. **Projeto e agente na tabela.** Com dois projetos ou mais, um filtro acima da tabela e o nome do projeto antes do objetivo; com um
   projeto nada muda. Antes da primeira tentativa, a coluna Attempts diz quem pega a tarefa (`0 · alpha` ou `0 · automatic`). A coluna
   de ações cresceu para caber Approve, Retry, Move e Cancel sem cobrir o texto da causa.

## Consequências

- O guia (`docs/user-guide.md`) descreve o fluxo e corrige duas frases antigas: um agente Structured do Claude Code pede permissão ao
  Cortex (ADR 0030), não tem tudo negado.
- Fica sem correção nesta sprint: uma tarefa criada fora do diálogo (MCP) com modelo para um agente Terminal continua esperando com a
  mensagem crua do Core; a tabela continua exigindo rolagem horizontal abaixo de ~1500 px de largura.

# ADR 0032 — Tasks em Agents de terminal: o fim do turno é o silêncio do terminal

- **Status:** aceito e implementado (2026-10-29).
- **Contexto:** o modo terminal (ADR 0006) é agora o padrão do diálogo Add agent. Até aqui um Agent de terminal ficava fora do Orchestrator (`task.agent_not_eligible`, `routing.terminal_mode`, `bind_execution` recusado) e o Console não podia enviar nada, porque o terminal só entrega bytes de tela: nenhum `turn_completed`, nenhum texto de resultado. O usuário pediu os dois de volta no modo terminal e escolheu como fim da Task um **período de silêncio** do terminal (e não uma tool MCP que o agente chama).

## Decisões

1. **Console.** O campo de instrução de um Agent de terminal fica habilitado com o Agent `READY`: o texto vai ao terminal da Session (`agent_terminal` + `write_terminal`) com Enter; um texto de várias linhas entra como bracketed paste. A saída continua sendo o terminal do card.
2. **Elegibilidade.** `Candidate.structured` e `ExclusionCode::TerminalMode` (`routing.terminal_mode`) foram removidos. Um Agent de terminal declara só `interactive_terminal` e `turn_completion` (`declared_by`, `orchestration.rs`): sem `streaming`, `interrupt`, `context_handoff`, `model_switching`, `workspace_isolation` nem `heartbeat`. Uma Task que exige isso, que depende de outras Tasks (handoff) ou que nomeia um modelo continua excluída com `routing.capability_missing`, com o motivo estável de sempre.
3. **Despacho.** `bind_execution` aceita a Session de terminal. `instruct` escreve a Task no terminal (`ESC[200~` Task `ESC[201~`, 400 ms, Enter) em vez de `send`; a decisão de modelo é ignorada (a Session não troca de modelo) e não há `interrupt` depois do envio.
4. **Fim do turno.** A Session marca `terminal_turn` quando o turno de uma Task começa. O Supervisor (S12) olha a cada `TERMINAL_QUIET_PERIOD` (15 s, relógio do Core): se o terminal não imprimiu nem recebeu digitação (`last_activity`) nesse tempo, chama `record_turn(Completed { result: None })`, que publica `session.turn_completed` com o `execution_id`; dali em diante vale o caminho da S8/S12 (verificação, `complete_without_verification`, liberação do Agent). Sem texto de resultado: a Task fecha sem `result`.
5. **Permissões da CLI.** Um Agent de terminal `BUSY` com uma Task ainda aceita `write_terminal`, e o card mantém o terminal ligado (`BUSY` herda a chave do `READY` anterior), para o usuário responder diálogos de confiança e de permissão.

## Limites conhecidos

- **Silêncio não é fim.** Um diálogo esperando resposta, ou uma CLI que fica calada por mais de 15 s pensando, fecha a Task cedo. O período é uma constante (`shortcut:` no código); vira setting quando isso doer.
- **Sem resultado.** Verificação baseada em texto e handoff para Tasks dependentes não existem para Agents de terminal.
- **Cancelar.** `interrupt` não existe no terminal: cancelar uma Task em curso para o Agent (caminho de falha de interrupt da S8) e o usuário o reinicia.
- **Não verificado contra a TUI real.** Os testes usam o runtime fake; o ritmo "paste, 400 ms, Enter" e o período de 15 s ainda não foram medidos no Claude Code, Codex e OpenCode reais.

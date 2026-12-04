# ADR 0051 — Uso das seis CLIs: estimativas de OpenCode e Kilo, pontes de status line

- **Status:** aceito (WIT-45).
- **Data:** 2026-11-21
- **Contexto:** a pessoa pediu que todas as CLIs mostrem um limite, com estimativa para OpenCode e Kilo e o status line de Claude Code e Antigravity consertado. Outra IA tinha começado o trabalho e parou no meio: leitores de Kilo, Cursor e Antigravity, configuração automática do `statusLine` e uma página de uso. Este ADR registra o que ficou e por quê. Complementa o ADR 0042.

## Estimativas, sempre rotuladas `(est.)`

Nenhuma das duas CLIs informa quanto resta do limite dos modelos gratuitos. A janela estimada conta as requisições no histórico local da própria CLI, sem chamada de modelo, contra o limite que o fornecedor documenta. O rótulo da janela termina em `(est.)` e `policy` diz a base da conta; a interface mostra os dois.

- **Kilo — `1h (est.)`:** requisições da última hora a modelos gratuitos do gateway (`providerID = 'kilo'` e `free` no `modelID`), contadas em `kilo db` como partes `step-start` (uma por requisição; esquema conferido no Kilo 7.8.32), contra **200 por hora por IP**. Outros aparelhos na mesma rede também contam e não aparecem. O saldo de `kilo profile --json` continua ao lado. A consulta não tem `%`: um shim `.cmd` o expandiria.
- **OpenCode — `Today (est.)`:** `steps` de `opencode stats --json --days 1 --standalone` (hoje, desde a meia-noite local) contra **100 por dia**, o limite documentado de um modelo gratuito (LongCat 2.5 Free). Outros modelos gratuitos podem ter outro limite; a estimativa só aparece sem plano Go, cujas janelas reais vêm de `opencode --standalone api get /api/experimental/usage/limits`. OpenCode 2 não tem `db`.
- Sem horário de reset conhecido, a janela diz `Reset time not reported`. Acima do limite, o uso fica em 100% e a janela continua na tela.

## Pontes de status line

- **Snapshot vazio:** Claude Code chama o status line no início da sessão, antes de qualquer resposta, sem `rate_limits`; o Antigravity pode mandar um status sem `quota`. As duas pontes gravavam o snapshot assim mesmo e apagavam a última leitura boa. Agora só gravam quando há ao menos uma janela.
- **Antigravity:** um bucket intocado vem com `reset_time` 1970 e `reset_in_seconds` 0, que viram `null`. Os buckets têm o mesmo comprimento (`3p-weekly`, `gemini-weekly`): cada janela guarda o nome do bucket, em vez de duas `Weekly`.
- **Configuração automática** (decisão da outra IA, mantida): no início, o Cortex aponta o `statusLine` de `~/.claude/settings.json` e de `~/.gemini/antigravity-cli/settings.json` para a ponte e guarda o comando anterior, que a ponte continua executando. Restrições acrescentadas: um `statusLine` já ligado à ponte não é regravado (a regravação ordenava as chaves e reformatava o arquivo da pessoa a cada início), e uma CLI que nunca rodou aqui (sem a pasta) não ganha arquivo de configuração. JSON inválido continua intocado.

## Cursor lê o token do `auth.json`

O ADR 0042 dizia que o Cortex nunca abre arquivo de credencial. O Cursor Agent não tem comando de uso; o leitor (da outra IA, mantido) roda `status` para o próprio Cursor renovar o token, lê `accessToken` de `%APPDATA%\Cursor\auth.json` e chama `DashboardService/GetCurrentPeriodUsage` em `api2.cursor.sh`, o serviço que o próprio Cursor usa. O token fica em `Secret`, só na memória e só nesse pedido HTTPS; nunca é gravado nem registrado. A rota é interna do Cursor e pode mudar.

## Leitores que rodam comandos da CLI moram no adaptador

`opencode.rs` (em infraestrutura) já tinha `--json` e o teste de arquitetura falhava desde o WIT-36 (ADR 0009: detalhes de CLI só nos adaptadores). Os leitores de OpenCode e Kilo passaram para `cortex-runtime-opencode` e `cortex-runtime-kilo`; `clip` e `command_for` passaram para `cortex_domain::usage`, usados por todos. Codex, Cursor, Claude Code e Antigravity continuam em infraestrutura (sem flags da lista; Cursor usa a rede).

## Interface

- A outra IA tirou o indicador da barra lateral e criou a página Workspace > CLI usage, em português e com estimativas calculadas no frontend a partir dos turnos dos agents do Cortex (o uso da pessoa fora do Cortex não contava). A página ficou, em inglês e sem conta própria: mostra as janelas, o saldo e a base da estimativa que o Core manda. Perguntada, a pessoa escolheu só a página: o indicador da barra lateral (`UsageMonitor`) e o resumo que só ele usava (`summarize`) saíram.
- Removidos por falta de uso: `RuntimeUsage.balance_usd/policy` (o DTO lê da leitura), `UsageMonitor::refresh_runtimes` (a primeira leitura da UI já lê tudo) e `NoLimitsUsage`.

## Verificação

- Sessões interativas reais: agy sem prompt (sem chamada de modelo) e Claude Code com um prompt em haiku; as pontes corrigidas gravaram `3p-*` com reset `null` e `rate_limits` de 5h e 7d.
- `crates/cortex-bootstrap/tests/usage_real.rs` (ignorado; lê as CLIs reais): as seis mostraram janela — Claude Code 5h e Weekly, Codex Monthly, OpenCode `Today (est.)`, Kilo `1h (est.)` e saldo, Antigravity três buckets, Cursor Monthly.

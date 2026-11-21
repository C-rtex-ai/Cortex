# ADR 0049 — Runtime Cursor, um processo por turno, em modo somente leitura

- **Status:** aceito (WIT-43).
- **Data:** 2026-11-21
- **Contexto:** o pedido era um adaptador para o Cursor Agent (binário `agent`, com `agent -p --output-format stream-json`, modo ACP a confirmar, nome do binário no Windows a confirmar). O spike usou a CLI real: Cursor Agent 2026.10.22-27dcf5f, plano Free, modelo `auto`. As decisões abaixo foram da pessoa, em 2026-11-21.

## O que a CLI é no Windows

Não existe `agent.exe`. O instalador oficial (`irm 'https://cursor.com/install?win32=true' | iex`) cria `%LOCALAPPDATA%\cursor-agent\` com os lançadores `agent.cmd`, `agent.ps1`, `cursor-agent.cmd` e `cursor-agent.ps1`. Eles escolhem a versão mais nova em `versions\<AAAA.MM.DD-commit>\` e rodam `node.exe index.js <args>` dali. O Cortex não usa shell (Plan §47.5), então o adaptador roda esse `node.exe` com o `index.js` como primeiro argumento. Ele acha a pasta pelos lançadores no `PATH` ou em `%LOCALAPPDATA%\cursor-agent` e escolhe a versão mais nova pela data do nome. Um executável configurado precisa ser o `node.exe` de uma dessas pastas, com o `index.js` ao lado.

Por isso o adaptador não declara `setup()` (ADR 0015). As sondas de setup rodam o executável com argumentos fixos, e `node.exe --version` diria a versão do Node, não a do Cursor. O setup mostra só o health, que diz se a CLI está instalada e onde, e o Cortex não instala o Cursor. Pelo mesmo motivo, a lista de modelos não é lida da CLI; o modelo é texto livre (`auto` por padrão).

## Modo padrão escreve sem perguntar; por isso, somente leitura

- `agent -p` no modo padrão (`agent`) **criou um arquivo sem perguntar**; o comando shell foi rejeitado.
- `agent acp` existe, embora não apareça no `--help` desta versão (a documentação cita). No modo `agent`, também aplicou a edição sem mandar `session/request_permission`. Além disso, não informa uso de tokens e não sai quando a entrada fecha.
- `--mode ask` recusou ("Ask mode — can't write files") e `--mode plan` só escreveu um plano. Nenhum arquivo foi criado nos dois casos.

Decisão: um processo por turno, `--mode ask`. Sem o Permission System (V2) o agente não edita nem roda comandos, como o Codex em `--sandbox read-only` (ADR 0009).

## Protocolo (conferido na CLI real)

- **Prontidão:** `node.exe index.js --version` imprime `2026.10.22-27dcf5f` sem chamar modelo. A versão vai para `identity().cli_version`.
- **Turno:** `node.exe index.js -p --trust --mode ask --output-format stream-json [--model <m>] [--resume <id>]`, na pasta do projeto. O prompt vai inteiro pela entrada padrão, que é fechada em seguida (conferido: o prompt por stdin é respondido).
- **Confiança na pasta:** sem `--trust`, `-p` numa pasta não confiada sai com 1 ("Workspace Trust Required"). O Cortex passa `--trust`, porque criar o projeto e iniciar um agent nele é a confiança da pessoa. Com `--mode ask`, o agente continua sem editar nem rodar comandos.
- **Eventos** (NDJSON, formato próximo do Claude Code):
  - `system/init` traz o `session_id`;
  - `assistant` traz o texto de cada mensagem;
  - `tool_call` (`started`/`completed`, um objeto `<tipo>ToolCall` com `args` e `result.success`, `result.rejected` ou `result.error`);
  - `result` (`subtype`, `is_error`, `result` e `usage{inputTokens, outputTokens, cacheReadTokens, cacheWriteTokens}`).

  O `usage` não está na documentação, que avisa que campos podem ser acrescentados, mas veio em todos os turnos. O processo sai com 0.
- **Conversa:** o `session_id` do primeiro turno vai em `--resume` nos seguintes (conferido: o segundo turno lembrou do primeiro).
- **Cancelar e fechar:** `interrupt` e `stop` encerram a árvore do processo do turno pelo `ProcessPort`.
- **Uso e custo:** do `usage` do `result`. Entrada = `inputTokens + cacheReadTokens + cacheWriteTokens` (no segundo turno, 205 + 14848: o `inputTokens` não inclui o cache), saída = `outputTokens`. O Cursor não informa custo, então o custo é indisponível e a tela diz "cost unavailable" (ADR 0047).
- **Monitor:** bloco sem limites (`NoLimitsUsage`, ADR 0048).
- **Fora:** modo terminal, `send_in`, skills e papel de Orquestrador não são declarados. Revisão 2026-11-21: o modo terminal e o papel de Orquestrador entraram no ADR 0052.

## Observado e fora do controle do Cortex

Os hooks do Claude Code da pessoa rodam também no Cursor. Rodando de um Git Bash, o Cursor executou esses hooks com o bash do `SHELL` e eles falharam, bloqueando as ferramentas. Pelo PowerShell, como o Cortex lança, rodaram normalmente. Numa pasta, um servidor da pessoa criou uma pasta `graft/`.

## Verificação

- Testes escritos antes do código e vistos falhando (o crate só com o módulo de testes não compilava).
- `cargo test -p cortex-runtime-cursor`: 11 ok, entre eles a suíte de contrato do domínio. Também passam os testes dos argumentos (script primeiro, `-p --trust --mode ask`), do `--resume` com o id do `init`, do id que poderia ser flag, das mensagens e do `result` como resultado, do uso só com tokens, das ferramentas iniciadas e concluídas, do `result` com erro e do stderr sem cores, da recusa de terminal, do executável configurado e da escolha da versão mais nova pela data.
- `cortex-bootstrap` lib e `runtime` ok (o teste de produção agora lista `cursor`); `cortex-desktop --bin` 78 ok. No setup, o Cursor aparece como `not_installed`, sem instalação nem sondagem de login. O teste `architecture` falha só nos hits antigos de `usage/opencode.rs`.
- CLI real (Cursor Agent 2026.10.22, plano Free, modelo `auto`), pasta nova e não confiada: `cargo test -p cortex-bootstrap --test cursor -- --ignored` passou em 35 s.
  - Dois turnos concluídos com `--resume`: o segundo respondeu a palavra do primeiro (`OK`). O monitor somou `AgentsUsage { turns: 2, input_tokens: 29804, output_tokens: 93, cost_usd: None }`, e nenhum processo sobrou.
  - Pedido de criar arquivo: turno concluído com "Ask mode is on — cannot create files", e o arquivo não existe.
- Não conferido: o Cursor deslogado e uma atualização em `versions\staged` (o lançador a promove; o Cortex usa a versão mais nova já instalada).

# ADR 0050 — Runtime Antigravity, um processo por turno (`agy -p`, stream-json)

- **Status:** aceito (WIT-44).
- **Data:** 2026-11-21
- **Contexto:** o pedido mandava rodar `agy --help`, ler a documentação oficial antes de desenhar, e parar se não houvesse interface programática. Há interface: `agy` 1.5.12 documenta o modo não interativo `-p` com `--output-format stream-json`, a entrada `--input-format stream-json` e um servidor `agy acp` (antigravity.google/docs/cli/headless, /cli/acp, /cli/reference). As decisões abaixo foram da pessoa, em 2026-11-21.

## Permissões: a config da pessoa aprova tudo

A config do `agy` da pessoa (`~/.gemini/antigravity-cli/settings.json`) tem `toolPermission: "always-proceed"`. Além disso, a documentação diz que `write_file` é "auto-allowed in workspace". No `-p`, a escrita aconteceu sem pergunta nestas configurações: na config da pessoa, com `toolPermission: "request-review"` e com uma regra `ask` para `write_file(*)`.

Funcionou `--settings '{"toolPermission":"request-review","permissions":{"deny":["write_file(*)"]}}'`, que vale só para a sessão e nunca é gravado:

- a escrita foi recusada ("Matches user-configured deny rule"), e regras deny vencem em todos os modos;
- comandos, web e MCP pedem revisão, e o `-p` não pode perguntar, então os nega sem erro (soft-deny): o processo sai com 0, o `result` lista `denied_actions` e o stderr explica;
- leituras continuam liberadas.

`toolPermission: "strict"` também recusou a escrita, mas nega até leituras. O adaptador nunca passa `--dangerously-skip-permissions`.

## Protocolo (conferido na CLI real)

- **Executável:** `agy.exe`, configurado, no `PATH` ou em `%LOCALAPPDATA%\agy\bin`, a pasta do instalador oficial (`irm https://antigravity.google/cli/install.ps1 | iex`, que é o que o setup do ADR 0015 roda).
- **Prontidão:** `agy --version` imprime `1.5.12` sem chamar modelo; a versão vai para `identity().cli_version`.
- **Login (setup):** não há comando de status. O adaptador usa `agy models`: se lista modelos, o login está feito; uma saída com "authentication required" (o erro documentado para quem não entrou) indica que falta login; qualquer outra coisa fica desconhecida.
- **Turno:** `agy --input-format stream-json --output-format stream-json [--model <m>] --settings <regras> [--conversation <id>] -p ""`, na pasta do projeto. O prompt vai pela entrada padrão como `{"event":"user","message":{"content":"…"}}`, e a entrada é fechada em seguida. Fechada a entrada, o processo termina o turno e sai com 0. `-p` consome o argumento seguinte como prompt, por isso vai por último e vazio.
- **Eventos:**
  - `init` traz o `conversation_id`;
  - `step_update` (`step_index`, `state` `ACTIVE`, `DONE` ou `ERROR`, `step_type`): `agent_response` traz o texto em `text_delta`, e `tool` traz `tool_name` e `tool_info.parameters`;
  - `result` traz `status` (`SUCCESS`), `response`, `usage{input_tokens, output_tokens, thinking_tokens, cache_read_tokens, total_tokens}` e `denied_actions`.
- **Conversa:** o `conversation_id` vai em `--conversation` nos turnos seguintes (conferido: o segundo turno lembrou do primeiro).
- **Uso:** o `usage` do `result` é cumulativo na conversa, mesmo em processo novo: o 2º turno trouxe 43658 tokens de entrada, 21739 do 1º mais os seus, e `num_turns: 2`. A parte do turno é a diferença para o `result` anterior da mesma conversa. Entrada = `input_tokens + cache_read_tokens`, saída = `output_tokens + thinking_tokens`. Custo: o `agy` não informa; a tela diz "cost unavailable".
- **Cancelar e fechar:** `interrupt` e `stop` encerram a árvore do processo do turno pelo `ProcessPort`.
- **Monitor:** bloco sem limites (`NoLimitsUsage`, ADR 0048). Há uma cota semanal no plano, mas nenhuma interface a informa.
- **Fora:** modo terminal, `send_in`, skills e papel de Orquestrador não são declarados. Revisão 2026-11-21: o modo terminal e o papel de Orquestrador entraram no ADR 0052.

## Custo do modo por turno

Cada processo `-p` leva de 28 a 35 s até a primeira resposta. Num processo persistente (`--input-format stream-json`), o 2º turno levou 3,9 s, mas esse modo não tem cancelamento cooperativo: um interrupt teria de matar a sessão. A pessoa escolheu o modo por turno, que mantém o interrupt e reaproveita o padrão do Kilo e do Cursor.

## Verificação

- Testes escritos antes do código e vistos falhando (o crate só com o módulo de testes não compilava).
- `cargo test -p cortex-runtime-antigravity`: 13 ok, entre eles a suíte de contrato do domínio. Também passam os testes:
  - dos argumentos e do prompt como mensagem stream-json, e do `--conversation` com o id do `init`;
  - das regras e da ausência do bypass, e do id que poderia ser flag;
  - do texto mostrado quando o passo termina, do uso como diferença na conversa e do recomeço numa conversa nova;
  - dos passos de ferramenta, do `result` sem sucesso e do stderr sem cores;
  - da recusa de terminal, do executável (configurado, no `PATH` e na pasta do instalador) e da leitura de login e modelos.
- `cortex-bootstrap` lib e `runtime` ok (o teste de produção agora lista `antigravity`); `cortex-desktop --bin` 78 ok. Os testes da lista de runtimes passaram a escolher as linhas pelo id, porque `antigravity` vem antes de `claude-code` na ordem. O teste `architecture` falha só nos hits antigos de `usage/opencode.rs`.
- CLI real (`agy` 1.5.12, modelo `gemini-3.8-flash-low`): `cargo test -p cortex-bootstrap --test antigravity -- --ignored` passou em 97 s.
  - Dois turnos concluídos com `--conversation`: o segundo respondeu a palavra do primeiro (`OK`). O monitor somou `AgentsUsage { turns: 2, input_tokens: 43486, output_tokens: 2, cost_usd: None }`: a soma das diferenças é o total cumulativo da conversa. Nenhum processo sobrou.
  - Pedido de criar arquivo: turno concluído com "I was unable to create the file `probe.txt` because a configured deny rule…", e o arquivo não existe.
- Não conferido: o `agy` deslogado (a leitura de login supõe o erro documentado "authentication required") e o instalador do setup.

# ADR 0052 — Kilo, Cursor e Antigravity: modo terminal e papel de Orquestrador

- **Status:** aceito (WIT-46).
- **Data:** 2026-11-21
- **Contexto:** os adaptadores de Kilo, Cursor e Antigravity (ADR 0048, 0049, 0050) recusavam o modo terminal e o papel de Orquestrador. A pessoa pediu uma adaptação completa: orquestrador, modo terminal, uso. O uso está no ADR 0051; este ADR trata dos outros dois.

## Modo terminal

Como no Codex, que também roda um processo por turno no modo estruturado: o modo terminal é a TUI da própria CLI num ConPTY, no processo único da sessão, pelo `cortex_domain::terminal_session` compartilhado (prontidão no primeiro byte desenhado, bytes como `Terminal`, sem `send` nem `interrupt`). Nada de verificação de versão antes: a TUI é a interface. O adaptador só monta a linha de comando:

| CLI | Linha de comando | Perguntas | YOLO |
| --- | --- | --- | --- |
| Kilo | `kilo [--model <m>]` | as mesmas regras do turno (`KILO_CONFIG_CONTENT`: edição, comando e web fetch em `ask`) perguntam à pessoa na TUI | `--auto` (aprova o que as regras não negam) |
| Cursor | `node index.js --trust [--model <m>]` | as da própria CLI; `--trust` evita a pergunta de confiança na pasta do Projeto, como no modo estruturado (decisão da pessoa) | `--force` |
| Antigravity | `agy [--model <m>] --settings {"toolPermission":"request-review"}` | o agy pergunta antes de cada ferramenta, mesmo que a configuração da pessoa diga `always-proceed`; numa pasta nova ele pergunta se confia nela | `--dangerously-skip-permissions`, no lugar das settings |

## Orquestrador

O ADR 0035 pede: só modo estruturado; nenhuma ferramenta embutida; o servidor MCP do Cortex como única fonte de ferramentas, com a credencial da sessão fora da linha de comando e de qualquer arquivo; o charter como instrução de sistema.

- **Kilo: hospeda.** Em cada turno, `kilo run --agent cortex-orchestrator`. O `KILO_CONFIG_CONTENT` da sessão (variável de ambiente, nunca arquivo) ganha o servidor `cortex` (`type: remote`, `url: {env:CORTEX_MCP_URL}`, `Authorization: Bearer {env:CORTEX_MCP_TOKEN}`; o Kilo substitui `{env:…}`, verificado com `kilo mcp list`) e o agente `cortex-orchestrator` com o charter como `prompt` e `tools: {"*": false, "cortex_*": true}`, que também desliga servidores MCP da própria pessoa. Terminal com papel de Orquestrador é recusado também no adaptador. Verificado de verdade (`real_kilo_orchestrator_calls_a_cortex_tool`, modelo gratuito): o Orquestrador chamou `list_projects` e respondeu o nome que só o Cortex sabia; pedido para ler um arquivo do Projeto, respondeu que só tem as ferramentas do Cortex.
- **Antigravity: não hospeda, por enquanto.** O agy só lê servidores MCP de arquivo (`~/.gemini/config/mcp_config.json` ou `<workspace>/.agents/mcp_config.json`), sem expansão de variável documentada: a credencial teria de ficar em disco, e o `--settings` está na linha de comando. Também não há como tirar as ferramentas embutidas (só negá-las por regra) nem flag de instrução de sistema.
- **Cursor: não hospeda, por enquanto.** Mesmo motivo: MCP só em `~/.cursor/mcp.json` ou `<projeto>/.cursor/mcp.json`.
- **Caminho possível, a decidir pela pessoa:** rodar o Orquestrador do agy ou do Cursor numa pasta de trabalho do Cortex, por sessão (`--workspace` no Cursor; a pasta de trabalho no agy), com o `mcp_config.json`/`mcp.json` e as regras de negação ali, apagados ao fim da sessão, e o charter no primeiro prompt. A credencial da sessão ficaria num arquivo durante a sessão: é essa a troca que precisa de aprovação.

Verificado: TUI de cada uma num ConPTY (Kilo 7.8.32 desenha só o logo em blocos, sem texto legível depois dos movimentos de cursor; Cursor 2026.11.19 desenha `Cursor Agent`; agy 1.5.14 desenha o logo e a pergunta de confiança), as três flags de YOLO aceitas, e o teste real `real_<cli>_terminal_draws_its_interface_resizes_and_stops_without_leftovers` (desenha, redimensiona, recusa `send`, para sem processo sobrando) para as três.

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

Verificado: TUI de cada uma num ConPTY (Kilo 7.8.32 desenha só o logo em blocos, sem texto legível depois dos movimentos de cursor; Cursor 2026.11.19 desenha `Cursor Agent`; agy 1.5.14 desenha o logo e a pergunta de confiança), as três flags de YOLO aceitas, e o teste real `real_<cli>_terminal_draws_its_interface_resizes_and_stops_without_leftovers` (desenha, redimensiona, recusa `send`, para sem processo sobrando) para as três.

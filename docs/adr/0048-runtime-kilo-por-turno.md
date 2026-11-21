# ADR 0048 — Runtime Kilo, um processo por turno (`kilo run --format json`)

- **Status:** aceito (WIT-41).
- **Data:** 2026-11-21
- **Contexto:** o pedido era um adaptador para o Kilo sobre `kilo acp`, partindo do adaptador do OpenCode, porque o Kilo deriva dele. O spike na CLI real (Kilo 7.8.32, `@kilocode/cli`, última versão no npm em 2026-11-21) mostrou que o ACP não completa um turno nesta máquina. A pessoa escolheu, em 2026-11-21, um adaptador por turno sobre `kilo run --format json`, no padrão do Codex (ADR 0009).

## Por que não ACP

`kilo acp` responde `initialize` (`agentInfo` Kilo 7.8.32, `authMethods` kilo-login) e `session/new` (`configOptions` de modelo, esforço e modo) como o OpenCode, e sai com código 0 quando a entrada fecha. Mas `session/prompt` nunca chega ao modelo: foram 5 tentativas, em 3 modelos grátis, com e sem as regras de permissão do Cortex e com `--pure`. Não veio nenhum `session/update` nem erro por 45 a 180 s. O log do próprio Kilo para em `kilo-sessions … full sync`, sem o `llm runtime selected` que `kilo run` registra logo em seguida.

## Protocolo (conferido na CLI real)

- **Executável:** `kilo.exe`. O npm põe no `PATH` só os atalhos (`kilo`, `kilo.cmd`). O binário nativo fica em `<prefixo npm>\node_modules\@kilocode\cli\node_modules\@kilocode\cli-windows-x64\bin\kilo.exe`, ou `…-baseline\…` em processadores sem AVX2. O adaptador procura nessa ordem: `kilo.exe` no `PATH`, ao lado de um `kilo.cmd` do `PATH` e no prefixo padrão `%APPDATA%\npm`. Um executável configurado precisa ser `.exe`.
- **Prontidão:** `kilo --version` imprime `7.8.32` sem chamar modelo. Código 0 deixa a sessão pronta, e a versão vai para `identity().cli_version`.
- **Turno:** `kilo run --format json [--model <provedor/modelo>] [--session <id>]`, na pasta do projeto. O prompt vai inteiro pela entrada padrão, que é fechada em seguida. Uma linha JSON por evento, todas com `sessionID`:
  - `text` (`part.text`): o texto para a pessoa; o último é o resultado;
  - `tool_use` (`part.callID`, `part.tool`, `part.state.status` `completed` ou `error`, `input`, `output`, `error`);
  - `step_finish` (`part.tokens{input, output, reasoning, cache{read, write}}`, `part.cost`, `part.reason`). Um turno com ferramentas tem vários passos; o último tem `reason` diferente de `tool-calls`;
  - `error` (`error`, texto): o turno falhou.
  O processo sai com 0 quando o turno termina bem e com 1 quando falha.
- **Conversa:** o `sessionID` do primeiro turno vai em `--session` nos seguintes (conferido: o segundo turno lembrou do primeiro). Um id fora de `[A-Za-z0-9_]`, ou começando com `-`, não é passado à CLI.
- **Cancelar e fechar:** um turno é um processo. `interrupt` e `stop` encerram a árvore desse processo pelo `ProcessPort`. Entre turnos não há processo, e não sobra processo nem daemon (`kilo daemon status`: not running).
- **Permissões:** o Kilo lê config inline de `KILO_CONFIG_CONTENT`, não de `OPENCODE_CONFIG_CONTENT`. O adaptador junta a esse JSON `{"permission":{"edit":"ask","bash":"ask","webfetch":"ask"}}`, a política do OpenCode. Sem `--auto`, `kilo run` rejeita sozinho tudo o que perguntaria: numa escrita, o arquivo não foi criado e o turno falhou com `run ended with an auto-rejected permission`. As regras específicas venceram a regra `"*": {"*": "allow"}` da config global da pessoa. O adaptador nunca passa `--auto`. Um `KILO_CONFIG_CONTENT` do ambiente do Cortex que não seja um objeto JSON impede o início, porque não poderia levar as regras.
- **Uso e custo:** a soma dos `step_finish` do turno. Entrada = `input + cache.read + cache.write`, saída = `output + reasoning`, custo = soma de `cost`. Se algum passo vier sem custo, o custo do turno fica desconhecido. Vai em `RuntimeEvent::Usage` antes do `TurnEnded` (ADR 0047). Nos modelos grátis o custo é `0`.
- **Fora:** modo terminal, `send_in` (worktree), skills e papel de Orquestrador não são declarados. Revisão 2026-11-21: o modo terminal e o papel de Orquestrador entraram no ADR 0052.

## Monitor

O Kilo não informa limites de plano que o Cortex possa ler. O monitor mostra para ele um bloco "Unavailable" com o motivo e a linha "Cortex agents since …" (escolha da pessoa em 2026-11-21). Quem lê é um leitor compartilhado que não chama a CLI. Cursor e Antigravity vão usar o mesmo.

## Verificação

- Testes escritos antes do código e vistos falhando (o crate só com o módulo de testes não compilava).
- `cargo test -p cortex-runtime-kilo`: 15 ok, entre eles a suíte de contrato do domínio (`runtime_contract::run`: sessão, stop idempotente, ambiente, início que falha sem processo, nenhum processo entre turnos, turno que cai sem derrubar a sessão, interrupt, recusa de `send_in` e de Orquestrador). Também passam os testes dos argumentos, da continuação por `--session`, do id que poderia ser flag, das regras de permissão, do uso somado por passo, do custo ausente, das ferramentas, do erro e do stderr sem cores, da recusa de terminal, do executável e da leitura de login e modelos.
- `cortex-infrastructure` (usage) 32 ok; `cortex-bootstrap` lib e `runtime` ok (o teste de produção agora lista `kilo`); `cortex-desktop --bin` 78 ok. O teste `architecture` falha só nos hits antigos de `crates/cortex-infrastructure/src/usage/opencode.rs` (`--json`). Nenhum hit é do Kilo, e o mapa de dependências, que ganhou `cortex-runtime-kilo`, passa.
- CLI real, modelo `kilo/kilo-auto/free`: `cargo test -p cortex-bootstrap --test kilo -- --ignored` passou em 34 s.
  - Dois turnos concluídos na mesma conversa: o segundo respondeu a palavra do primeiro (`OK`). O monitor somou `AgentsUsage { turns: 2, input_tokens: 56580, output_tokens: 52, cost_usd: Some(0.0) }`, e nenhum processo sobrou.
  - Pedido de criar arquivo: `session.turn_failed`, `runtime_error`, "run ended with an auto-rejected permission; pass --auto for autonomous use", e o arquivo não existe.
- Não conferido: o Kilo sem login (o leitor de login lê a contagem de credenciais, mas não se sabe se os modelos grátis funcionam deslogado) e a escolha automática do build `baseline` num processador sem AVX2. Nesse caso, configure `runtimes.kilo.executable`.

# ADR 0053 — Sonda do status line no início e pasta de uso por pessoa

- **Status:** aceito.
- **Data:** 2026-11-21
- **Contexto:** o monitor de uso de Claude Code e Antigravity mostrava "ainda não recebeu" ou número velho, mesmo com a ponte instalada. Duas causas. (1) O status line só roda numa sessão interativa; sem ela o snapshot envelhece (fica `stale` após 10 min) e nada o renova. A pessoa decidiu que o Cortex deve pedir a atualização ao iniciar. (2) A pasta `usage` (ponte e snapshot) seguia a pasta de dados do workspace aberto (`<workspace>\.cortex\usage`), mas o `statusLine` do `settings.json` de cada CLI guarda um caminho só, o do último workspace que iniciou: trocar de workspace deixava a ponte gravando num lugar e o monitor lendo em outro. Complementa os ADRs 0042 e 0051 e reverte, para Claude Code e Antigravity, a escolha de 2026-11-17 de não usar sonda ativa.

## Decisão

- **Pasta por pessoa.** Ponte, snapshot e a pasta da sonda ficam em `%LOCALAPPDATA%\Cortex\usage` sempre que a pasta de dados vem do histórico de workspaces ou do padrão. Pasta fixada (`CORTEX_DATA_DIR`, testes, `start_isolated`) mantém `usage` dentro dela. O próximo início repõe o `statusLine` no caminho novo, preservando o comando original.
- **Sonda no início.** Se o snapshot tem mais de 10 min (ou não existe), uma thread abre a CLI num terminal oculto da própria runtime (`AgentRuntime::start` em modo terminal, pasta `usage\probe`), responde à pergunta de confiança da pasta, manda uma mensagem mínima ("Reply with the single word ok."), espera a ponte gravar um snapshot novo (até 120 s) e encerra a sessão. Claude Code usa `--model haiku`; Antigravity, o modelo que a CLI já tem. Não roda com `start_isolated` (sem home do usuário), então testes não gastam cota. Falha vira `usage.probe_failed` no log; a ponte passiva segue valendo.
- **Pergunta de confiança.** O Claude Code seleciona **"No, exit"** por padrão: Enter sozinho encerra a CLI. A sonda manda seta para baixo e Enter. A pergunta é reconhecida sem espaços (o terminal desenha as palavras por movimentos de cursor), incluindo o texto atual "Is this a project you created or one you trust?".

## Custos e efeitos

- Cada início com snapshot velho gasta uma mensagem curta de cota em cada CLI, dispara os hooks da pessoa e cria uma transcrição na pasta da sonda.
- A pasta `usage\probe` passa a constar como confiável em `~/.claude.json` (uma vez).
- Verificado de verdade em 2026-11-21: Claude Code (com a pergunta de confiança) e Antigravity gravaram snapshot novo em cerca de 15 s. Teste: `cargo test -p cortex-bootstrap --test usage_real the_start_asks -- --ignored --nocapture` (fecha o app antes: usa a pasta real e gasta cota).

## Não verificado

- O `TrustPromptWatch` do terminal de agentes Claude Code (`trust_prompt.rs`) só conhece os textos antigos da pergunta ("trust this folder"); o texto atual não bate e a interface pode não oferecer a resposta. Fora do escopo desta mudança.
- Antigravity com pasta nunca confiada: a pergunta dele não foi observada; a sonda manda Enter se o texto parecer a pergunta de confiança.

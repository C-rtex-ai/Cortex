# ADR 0058 — Ponytail como infraestrutura padrão e o navegador Obscura

- **Status:** aceito (WIT-59, MAJOR UPDATE P2)
- **Data:** 2026-12-02
- **Contexto:** P2 do "CORTEX — MAJOR ENGINEERING UPDATE" (P0+P1 na ADR 0057). Duas frentes: (1) o Ponytail (DietrichGebert/ponytail, MIT, 5.3.3), conjunto de regras "menor mudança completa" com um ledger de custo por tarefa, instalado em cada runtime pelo mecanismo que ele realmente tem, com uma aba própria; (2) o Obscura (h4ckf0r0day/obscura, Apache-2.0, 0.2.8), navegador headless que o Cortex instala e roda para o orquestrador pesquisar na web.

## Decisões

1. **Ponytail por runtime, pelo mecanismo real.** A `PonytailPort` (domínio) lê só arquivos — nunca processos — porque a aba pergunta a cada 5 s:
   - Claude Code: plugin com hooks (`~/.claude/plugins/installed_plugins.json` dá a versão, `settings.json` → `enabledPlugins` diz se está ligado). Os hooks rodam `node`; sem `node` no PATH o estado é `node_missing`.
   - Codex: plugin com hooks (`[plugins."ponytail@ponytail"]` no `config.toml`, versão pela pasta do cache). Os dois hooks só rodam depois que uma pessoa confia neles em `codex /hooks`; até lá o estado é `untrusted` e a aba diz isso. O Cortex nunca confia em hooks pela pessoa.
   - OpenCode e Kilo: plugin npm `@dietrichgebert/ponytail` na config global: `~/.config/opencode/opencode.jsonc`, e para o Kilo `~/.config/kilo/opencode.json` (onde `kilo plugin --global` grava, não `kilo.jsonc`). O próprio plugin injeta as regras; sem hooks; a versão é resolvida pelo runtime e não aparece.
   - Antigravity: plugin de skills, sem hooks. `agy plugin install <url>` clona em `~/.gemini/config/plugins/ponytail` e não lista nada no `config.json` (só a instalação por marketplace lista); a versão vem do `.claude-plugin/plugin.json` do clone.
   - Cursor: hooks em `~/.cursor/hooks.json`, que exigem um checkout do Ponytail e `node`; o Cortex não instala (mostra o comando manual).
   Um arquivo ilegível vira `problem` (erro de integração), nunca um palpite.
2. **Instalação pelo setup existente.** `install_ponytail` roda os comandos de plugin de cada CLI (`claude plugin marketplace add|update` + `plugin install|update`, `codex plugin marketplace add|upgrade` + `plugin add`, `opencode plugin add`, `kilo plugin … --global`, `agy plugin install`) pelo `CommandPort`, como **o job de instalação do runtime setup** (`RuntimeSetupBoard::run_job`): um job por vez junto com as CLIs, cancelável pelo mesmo botão, cancelado e esperado no shutdown. A saída aparece como progresso e nunca vai para o log. Só o desktop instala; nenhuma ferramenta MCP instala software.
3. **Estados da aba.** Sobre os runtimes cuja CLI está nesta máquina (último check do setup): `integration_error` (arquivo ilegível ou última instalação falhou) > `not_installed` (nenhum) > `working` (todos instalados, ligados e com hooks rodando ou sem hooks) > `incomplete`. Versão: o Cortex fixa 5.3.3 e oferece "Update" para uma versão menor conhecida.
4. **Ledger real.** A aba lê `~/.config/ponytail/band/*.csv` (ou `$XDG_CONFIG_HOME`), parser RFC 4180 (campos com vírgula, aspas e quebra de linha), uma linha por `key` (a última vence, como o band reescreve), somas por projeto e as 10 tarefas mais recentes: custo, turnos, tempo de agente, tokens, testes. Sem ledger, diz onde ele aparecerá; nada é estimado.
5. **Obscura instalado pelo Cortex, fixado por SHA-256.** `obscura-x86_64-windows.zip` (72 738 380 bytes, SHA-256 `467bce9ce8b3c8dbc5759b0da3aa22737b6d2ceba50c819bb602093768a54417`, o digest que o GitHub mostra no release) é baixado para `%LOCALAPPDATA%Cortex	oolsobscura.download` (a pasta de dados do usuário, como o Whisper: uma instalação, não uma por workspace), mantido só se tamanho e digest conferem, e só os `.exe`/`.dll` são extraídos, planos, em `toolsobscurabaixado para `<dados>/tools/obscura/.download`, mantido só se tamanho e digest conferem, e só os `.exe`/`.dll` são extraídos, planos, em `<dados>/tools/obscura/0.2.8/`.2.8` (nenhuma entrada fora da pasta); um marcador gravado por último. Instalação pelo mesmo `run_job`, com progresso em bytes e cancelamento entre blocos.
6. **Sessões como processos do Cortex.** Uma sessão é `obscura mcp` lançado pelo Process Manager: Job Object próprio (a árvore morre com a sessão e com o Cortex), registro em `processes.json` para a recuperação de órfãos, listado em Processes sob a Session do Agent que a abriu. O Cortex fala MCP por stdio (uma mensagem JSON por linha): handshake com timeout de 30 s, cada chamada com 90 s, sessão ociosa fechada após 10 min por uma thread de varredura, no máximo 4 abertas, todas fechadas quando o Core entra em drain.
7. **Ferramentas para o orquestrador.** `browser_open`, `browser_action`, `browser_close`, `browser_sessions`, `browser_fetch` no servidor MCP do Cortex, sob a ação `use_browser` (classe write: nunca durante o drain), permitida ao orquestrador e ao usuário, negada a workers. Só um Agent abre sessão (é dono do processo); cada um vê e age só nas suas. Endereços só `http`/`https` com host; ações limitadas a navegação (`navigate`, `snapshot`, `click`, `fill`, `type`, `press_key`, `select_option`, `wait_for`, `network_requests`, `console_messages`), sem `evaluate`, `pdf` nem `screenshot`. Respostas cortadas em 60 000 caracteres, dizendo que foram cortadas.
8. **Sem atalhos de segurança.** O Cortex nunca passa `--allow-private-network` (localhost e a LAN ficam bloqueados pelo próprio Obscura), nunca usa o build stealth e nunca cai silenciosamente para o Chrome: sem Obscura as ferramentas falham com `browser.not_installed` e dizem onde instalar.
9. **Páginas.** Extensions ganha **Ponytail** (estado, tabela por runtime com versão e hooks, ação Install/Update ou o comando manual, ledger) e **Browser** (instalação com digest e progresso, tabela de sessões com agente, endereço, chamadas, horários, PID e Close). Ambas releem a cada 5 s / 3 s; controles com cantos de 6 px.

## Alternativas recusadas

- **CDP via `obscura serve --port 9222`:** exigiria um cliente WebSocket/CDP no Rust; o MCP por stdio dá as mesmas ações com um processo por sessão e nenhum porto aberto. O `serve` fica para quem quiser Playwright `connectOverCDP` fora do Cortex.
- **Editar as configs dos runtimes direto (JSONC, TOML):** cada CLI tem seu comando de plugin; editar arquivos dos outros quebraria formatos e comentários.
- **Instalar o Ponytail por `AGENTS.md` em cada projeto:** muda o repositório da pessoa; os plugins globais já cobrem os runtimes que o Cortex roda.
- **Reaproveitar o download do Whisper (`speech.rs`):** está no WIP não versionado do WIT-48; o Obscura tem o seu, igual em espírito (digest fixado, extração plana, marcador por último).

## Limites conhecidos

- A confiança dos hooks do Codex é detectada procurando "ponytail" nas tabelas `[hooks.state…]` do `config.toml`; esse formato ainda não foi visto com hooks confiados (a instalação real parou antes da confiança, que é da pessoa).
- OpenCode e Kilo são detectados por busca de texto do pacote na config JSONC: uma entrada comentada contaria como instalada.
- `browser_fetch` usa a saída do runner, que guarda os últimos 512 KiB; uma página maior perderia o começo.
- Uma sessão não fecha junto com a Session do Agent que a abriu; fecha por ociosidade, pela página ou no drain.

## Evidência

- Domínio: `ponytail.rs` (versões, `working`), `browser.rs` (URLs válidas, corte), `permission.rs` (`use_browser`: orquestrador sim, worker não).
- Infraestrutura: `ponytail/tests.rs` (9: cada runtime pelo seu arquivo, arquivo corrompido, hooks do Codex, ledger com aspas/quebras/linhas repetidas, comandos de instalação, modo padrão), `obscura/tests.rs` (7: instalação só com o digest certo, cancelamento, sem fallback, MCP por stdio com servidor falso, ociosidade e `close_all`, `fetch` sem rede privada).
- Aplicação: `ponytail/tests.rs` (4: estados, job de instalação em ordem, falha, recusas), `browser/tests.rs` (6: dono da sessão, worker negado, URL/ação/sessão alheia, limite, drain, instalação pelo job).
- MCP: catálogo e dicas das 5 ferramentas; `cortex-bootstrap/tests/mcp.rs` lista as 48.
- UI: `ponytail.test.tsx` (7), `browser.test.tsx` (4), navegação e sidebar com as duas páginas novas.
- Real, nesta máquina em 2026-12-02, com o OK do usuário (`crates/cortex-infrastructure/tests/p2_real.rs`, ignorados por padrão):
  - Obscura: 72 738 380 bytes baixados e conferidos pelo SHA-256 em 4,7 s; o zip traz `obscura.exe`, `obscura-worker.exe`, `vcruntime140.dll` e `vcruntime140_1.dll` (não depende do Visual C++ instalado). Sessão `obscura mcp` real: handshake, `navigate` em https://example.com ("Example Domain"), `snapshot`, `navigate` para `http://127.0.0.1:9/` recusado pelo SSRF guard do Obscura, `fetch` em Markdown (que omite o `<h1>` da página). Nenhum processo `obscura*` ficou vivo.
  - Ponytail instalado pelos comandos do Cortex: Codex (`marketplace add` + `plugin add`, 5.3.3, hooks `untrusted` até a pessoa confiar), OpenCode 2.2.7, Kilo 7.8.40 e Antigravity (6 skills). A primeira leitura não achou Kilo nem Antigravity (os caminhos acima); corrigido e coberto por teste. Claude Code já tinha 5.3.3 com hooks ativos. O ledger real tinha 241 tarefas.

# Cortex — Preparação para open source

Documento de auditoria e de estado. Não contém valores de segredos. Os caminhos citados são do repositório `Cortex-Core`. Data da auditoria: 2026-12-04, sobre o commit `4de70cb` (branch `feat/ui-redesign`).

## 1. Resumo executivo

O Cortex é um aplicativo desktop para Windows que executa CLIs de agentes de programação (Claude Code, Codex e OpenCode) como agentes gerenciados, controlados por uma única janela, por um servidor MCP local e por um comando `cortex` (ver seção 9 sobre essa contradição). O núcleo é um workspace Rust com 13 membros e uma UI em React/TypeScript dentro do Tauri 2.

O repositório **não está pronto para publicação**. A parte de código e de documentação para comunidade avançou nesta sessão. Continuam bloqueantes: a ausência de licença, o histórico Git com material que não deve ser público (`apps/commercial/`, pesquisa de engenharia reversa de produto de terceiro, arquivos JSON de dezenas de MB) e a falta de um gate de formatação.

Nenhuma publicação, commit ou push foi feito. Nenhuma configuração do GitHub foi alterada.

## 2. Escopo da auditoria

- Auditado: `Cortex-Core` (repositório git com `origin` em `C-rtex-ai/Cortex`).
- Fora do escopo, mas identificado: a pasta `Cortex` que contém `Cortex-Core` tem um `.git` próprio sem commits, que não rastreia nada; `Cortex-MyCortex` é outro repositório (`C-rtex-ai/MyCortex`, um commit); `Cortex-CortexEdit` e `Cortex-V1.5-Launch` não são repositórios. Nenhum deles deve ser publicado junto com o `Cortex-Core`.
- Não auditado a fundo: conteúdo de `docs/` (inclui ADRs em português), `Planning/`, `comandos/`, `research/` e `graphify-out/`, além de `graft/` (240 arquivos rastreados, apesar de estar no `.gitignore`).

## 3. Arquitetura e tecnologias

| Parte | Tecnologia / local | Observação |
| --- | --- | --- |
| Núcleo | Rust 2024, `rust-version` 1.89, 13 membros do workspace (`Cargo.toml`) | Camadas: `cortex-domain` ← `application`/`infrastructure`/`runtime-*` ← `bootstrap` ← `apps/desktop/src-tauri`. Regras verificadas por teste de arquitetura. |
| Adapters de runtime | `cortex-runtime-claude-code`, `-codex`, `-opencode`, e também `-kilo`, `-cursor`, `-antigravity` | O README cita três adapters. Os três extras existem no workspace; a maturidade deles não foi verificada nesta sessão. |
| Host desktop | Tauri 2, `apps/desktop/src-tauri` | Ver contradição de versão na seção 9. |
| UI | React 19, TypeScript, Vite, Vitest (`apps/desktop/ui`) | Fala com o núcleo só por IPC do Tauri. |
| Site público | `apps/landing` (Vite, ADR 0007) | Não faz parte do app. |
| Documentação | `apps/docs` | Não faz parte do app. |
| Vídeo | `apps/commercial` (HyperFrames/Remotion) | Só no histórico e em disco (ver seção 6). |
| Servidor MCP | `cortex-mcp`, HTTP em `127.0.0.1`, OAuth 2.1 para clientes remotos | Documentado em ADR 0008 e 0010. |
| Persistência | JSON atômico em diretório de dados por usuário | Sem banco de dados local. |
| Backend de beta | Supabase (uso de ativação e autenticação de beta) | Ver seção 6, item de infraestrutura. |

## 4. Evidências verificáveis de atividade

Medidas com `git` no commit `4de70cb`, em 2026-12-04:

- 240 commits em todas as referências; 152 alcançáveis a partir do HEAD.
- Primeiro commit em 2026-10-04; último em 2026-12-03.
- 3 endereços de autor distintos em todas as referências.
- 21 branches locais, 19 remotas, 0 tags.
- 467 crates Cargo de terceiros (`cargo metadata --locked`) e 209 pacotes npm instalados nas três aplicações de UI/site/docs.

Estas são medidas do repositório. Não há dados de usuários, downloads, estrelas ou adoção nesta análise, e nenhum número desses foi inventado.

## 5. Funcionalidades implementadas

Lista extraída do `README.md` e de `docs/development.md`. Itens marcados como "não implementado" nesses documentos estão fora desta lista.

- Projetos e agentes persistidos em JSON; estados de agente (CREATED, STARTING, READY, BUSY, PAUSED, STOPPING, STOPPED, FAILED, CRASHED) e ações start/stop/restart/pause.
- Papel de orquestrador de agente (ADR 0035) e tarefas/objetivos com retentativas e cancelamento.
- Adapters: Claude Code (modo estruturado ou terminal), Codex (somente leitura) e OpenCode (ACP).
- Servidor MCP local com 37 ferramentas (contagem do README; não reverificada nesta sessão), token de acesso e aprovação OAuth para clientes remotos.
- Tela de Runtimes: detecta CLIs e instala as que faltam pelos instaladores oficiais.
- Barramento de mensagens entre agentes (ADR 0025) e propostas de plano aprovadas pelo usuário (ADR 0031).
- Logs JSON com rotação, tela de processos e configuração em `config.json`.
- Instalador NSIS por usuário, não assinado (`docs/releases.md`, versão 0.2.0).

Limitações declaradas pelo próprio projeto: somente Windows; sem tela de configurações; sem atualização automática; sessões em memória.

## 6. Achados da auditoria

Classificação: **Bloqueante** (impede publicação), **Alto** (corrigir antes ou logo após), **Médio**, **Baixo**. Nenhum valor de segredo é reproduzido aqui.

### 6.1 Segredos e credenciais

Varredura por padrões (AWS, GitHub, Google, Slack, chaves estilo OpenAI/Anthropic, JWT, blocos de chave privada, atribuições genéricas `token=`/`password=`) sobre os 1.355 arquivos rastreados e sobre os 240 commits:

- **Nenhum segredo real identificado por padrão.** Todos os achados estão em fixtures de teste (módulos `#[cfg(test)]`, arquivos `*test*`), em testes de redação (`redaction.rs`) ou são o marcador `-----BEGIN PRIVATE KEY` sem corpo de chave. Verifiquei por entropia e por contexto; nenhum corpo de chave em base64 existe no histórico.
- `sb_publishable_…` em `crates/cortex-bootstrap/src/lib.rs` (constante `AUTH_PUBLISHABLE_KEY`). Chave publicável é desenhada para estar no cliente, mas **só é segura se as políticas RLS do Supabase estiverem corretas**. Verificar antes de publicar. Não é segredo de servidor (`sb_secret_` não aparece como chave real).
- `apps/desktop/ui/.env` está **rastreado** (uma variável: `ICONIFY_API_URL`, URL pública). Não é segredo, mas arquivos `.env` não devem ser rastreados. Remover do índice na publicação (`git rm --cached`), o que exige commit.
- Arquivo `client_secret_….apps.googleusercontent.com.json` existe no disco, está no `.gitignore` e **não aparece no histórico**. Não foi aberto. Se o conteúdo for um segredo real, ele está somente em disco local; isso não bloqueia publicação, mas não deve ser copiado para nenhum lugar.
- Limitação: varredura por padrões, sem `gitleaks` ou `trufflehog` (não instalados). Antes de publicar, rodar uma ferramenta dedicada sobre o histórico completo.

### 6.2 Histórico Git e material que não deve ser público — **Bloqueante**

- `apps/commercial/` aparece em 20 commits com cerca de 8.967 caminhos únicos (inclui dependências e `.agents/skills`). Não está na árvore atual, mas **continua no histórico**. Inclui imagens de fundo sem proveniência verificada. Remotion, usado no projeto, tem termos de licença próprios para uso comercial; verificar antes de qualquer decisão.
- `research/orca-reverse-engineering/` contém análise estática do `app.asar` de um produto de terceiro (Orca), com caminhos locais do autor. Risco de termos de uso e de propriedade intelectual. Decisão jurídica.
- Arquivos gerados muito grandes no histórico: `graphify-out/graph.json` (blobs de 17 a 23 MB) e `graft/.graph/wiring.json` (11 a 15 MB). O pacote de objetos tem cerca de 85 MiB. `graft/` está no `.gitignore`, mas 240 arquivos dele estão rastreados.
- Reescrever o histórico para remover esses itens (por exemplo, com `git filter-repo`) muda todos os hashes. **Não foi feito**: exige autorização explícita, e precisa de uma cópia de segurança e de checagem de forks existentes.

### 6.3 Dados pessoais, caminhos locais e infraestrutura — **Alto**

- Caminhos do usuário Windows (`C:/Users/…`) em 18 ocorrências na árvore (`apps/desktop/src-tauri/src/state.rs`, `crates/cortex-infrastructure/src/usage/*.rs`, `docs/qa/…`, `docs/perf-kit-goat-report.md`, `docs/adr/0030…`, `.git_broken_backup`) e em 63 linhas do histórico.
- Endereços de e-mail pessoais de provedor público: 5 ocorrências na árvore e 20 no histórico. Os demais endereços são de exemplo (`example.*`, `.invalid`, `.test`).
- Host do beta Supabase rastreado em 7 arquivos (ex.: `apps/desktop/src-tauri/tauri.conf.json`, `crates/cortex-infrastructure/src/beta_access.rs`, `apps/landing/public/beta/beta.js`). Ref. omitida neste documento.
- Host de túnel de desenvolvimento (`*.devtunnels.ms`) em 15 ocorrências: `crates/cortex-mcp/src/server.rs` (10), `crates/cortex-infrastructure/src/config.rs` (4) e `docs/adr/0010-mcp-acesso-remoto-oauth.md` (1). Parece um túnel pessoal; substituir por exemplo e confirmar.
- Host `cortex-ai.pntr.dev` em 12 ocorrências (finalidade não verificada; pode ser um domínio de rastreamento de campanha). Confirmar.
- Cerca de 225 arquivos citam identificadores internos (`WIT-*`, Linear, Supabase, `pntr.dev`). Não são segredos, mas revelam processo interno.
- Arquivos de rascunho e backup rastreados: `.claude/settings.json.graphify-bak`, `.claude/skills/graphify/SKILL.md.bak`, `.git_broken_backup` (ponteiro de worktree local `Cortex-wit22`).
- Diretórios internos rastreados: `Planning/` (inclui o nome de sprint com acentos), `comandos/`, `research/`, `CLAUDE.md`. Decidir o que fica público.

### 6.4 Licenças de dependências e de terceiros — **Médio**

- Cargo (467 crates de terceiros): MIT (105), MIT OR Apache-2.0 (221), Apache-2.0 OR MIT e variantes (~40), Unicode-3.0 (18), Zlib e variantes, Unlicense OR MIT, BSD-3-Clause (2), CC0 OR MIT-0 OR Apache-2.0 (2), Apache-2.0 WITH LLVM-exception. **MPL-2.0 em 5 crates**: `cssparser`, `cssparser-macros`, `dtoa-short`, `option-ext`, `selectors`. MPL-2.0 é copyleft por arquivo e compatível com distribuição Apache-2.0, desde que os arquivos MPL sejam mantidos como são. Nenhuma crate sem campo de licença.
- npm instalado (209 pacotes): MIT (159), Apache-2.0 (10), MPL-2.0 (6), ISC (6), BSD (9), **OFL-1.1 (4, fontes `@fontsource`)**, CC0-1.0 (3), MIT-0 (4). Nenhum pacote sem licença declarada.
- Falta um arquivo de avisos de terceiros (`THIRD_PARTY_NOTICES`), exigido por Apache-2.0, MPL-2.0 e OFL-1.1 na redistribuição. Gerar na publicação.
- Código portado de ccswap (MIT, ADR 0059): o aviso está em `crates/cortex-infrastructure/src/accounts/claude.rs` e aponta para `third_party/ccswap/LICENSE`, que não estava rastreado (ver 6.8).
- Skills de terceiros: `skills-lock.json` lista skills de `remotion-dev/skills` e outras fontes; `.agents/` e `.claude/skills/` contêm cópias. Licenças não verificadas.
- Assets sem proveniência verificada: `Cortex-layout/` (referência visual), `apps/landing/public/shots/` (capturas), `apps/commercial` (fundos de imagem). Confirmar direitos de cada um.

### 6.5 Segurança de dependências e instalação — **Médio**

- `cargo audit` e `npm audit` **não foram executados localmente** (ferramentas ausentes). Ambos rodam em `.github/workflows/dependency-audit.yml`, em PR, push na `main` e semanalmente.
- Releases não são assinadas (`docs/releases.md`). O documento já instrui a conferir o SHA-256. Assinatura de código é pendência de distribuição.
- O servidor MCP escuta em `127.0.0.1` com token; o risco de acesso remoto depende do túnel configurado pelo usuário. Modelo de ameaça em ADR 0008 e 0010 (não reauditado).

### 6.6 Qualidade técnica — **Alto**

- **`cargo fmt --all -- --check` falha**: 350 blocos de diferença em 60 arquivos. Um gate de formatação hoje quebraria o CI. A correção é mecânica (`cargo fmt --all`), mas mexe em 60 arquivos, e o branch de trabalho tem 386 arquivos modificados por outras sessões. Por isso **não foi aplicada nesta sessão**. Decisão: fazer a formatação em um commit isolado, depois de a árvore estar limpa, e então ativar o gate.
- `cargo clippy` não rodou nesta sessão (ver seção 8).
- Testes: ver seção 7.

### 6.7 Documentação — **Médio**

- Versão em três lugares diferentes: `README.md` e `docs/releases.md` dizem **0.2.0** (instalador); `Cargo.toml` (`[workspace.package]`) diz **1.5.0**; `apps/desktop/src-tauri/tauri.conf.json` diz **0.0.0**. Definir a fonte de verdade.
- Contradição sobre o CLI `cortex`: o `README.md` diz "sem `cortex` command-line tool"; `docs/development.md` seção 3 diz "Not implemented", mas o mesmo arquivo descreve o crate `cortex-cli` como enviado junto ao app como `cortex.exe`, e existe `apps/desktop/ui/scripts/stage-cli.mjs`. Confirmar qual é verdadeiro e corrigir os dois documentos.
- README cita três adapters de runtime; o workspace tem seis crates de runtime.
- `docs/development.md` e o README diziam que nada roda em pull requests; corrigido nesta sessão (ver seção 8).
- `docs/` e ADRs estão em português; o README está em inglês. Para público internacional, decidir o idioma oficial da documentação.

### 6.8 Reprodutibilidade do build — **Bloqueante**

- **Um clone limpo do commit `4de70cb` não compila o `cortex-desktop`.** `apps/desktop/src-tauri/tauri.conf.json` (linha 30) declara o recurso `../../../third_party/ccswap/LICENSE`, mas o diretório `third_party/` não tem nenhum arquivo rastreado. O build falha com `resource path ..\..\..\third_party\ccswap\LICENSE doesn't exist`. Isso também quebraria o job `checks.yml` do CI no `HEAD`.
- Correção aplicada no worktree: cópia do `LICENSE` MIT para `third_party/ccswap/LICENSE` (ver seção 8). Ainda precisa ser **adicionado ao índice e commitado**, o que não foi feito.
- A licença cita dois copyrights, do projeto ccswap e do claude-swap, que é a origem do port (ADR 0059). O cabeçalho de `crates/cortex-infrastructure/src/accounts/claude.rs` cita os dois, de forma consistente com o arquivo.

### 6.9 Pontos que não foram possíveis de verificar

- Não há scanner de segredos dedicado instalado.
- Não há acesso à página do programa Claude for OSS nesta sessão; os critérios da seção 10 são os gerais de publicação, não os do programa.
- O comportamento real do Windows (instalador, CLIs de agentes, WebView2) não foi testado nesta sessão.

## 7. Estado dos testes

**Resultado: não concluído.** Nenhum teste Rust foi executado com sucesso.

UI (worktree, `npm ci` com lockfile, Node v26.13.1): `npm ci` OK, `npm run typecheck` OK, `npm test` OK, `npm run build` OK.

Rust: `cargo test --workspace --locked --no-fail-fast` falhou em duas tentativas.

- Primeira tentativa: `Acesso negado (os error 5)` ao executar o `build-script-build` de `rustversion`. É o bloqueio por antivírus já registrado no histórico do projeto.
- Segunda tentativa, com `CARGO_PROFILE_DEV_BUILD_OVERRIDE_OPT_LEVEL=1`: o build do `cortex-desktop` passou do `third_party` (ver 6.8), mas falhou ao compilar `tauri-plugin-fs-2.5.2` (`cannot determine resolution for the macro ::core::write`, `import resolution is stuck`) e, por consequência, `cortex-bootstrap` (testes `hooks` e `collaboration_real`). O erro vem de dependência de terceiros, e a máquina tem apenas `stable` 1.98.1, enquanto o projeto declara `rust-version = 1.89`. A hipótese é incompatibilidade entre esse toolchain e a versão resolvida da crate. **Não confirmada**: falta testar com 1.89 (`rustup toolchain install 1.89`), o que não foi feito.

Testes com CLIs reais (`#[ignore]`): não executados, por design. Exigem CLI instalada e autenticada, e podem gastar tokens do modelo.

`cargo fmt --check` e `cargo clippy`: ver 6.6.

Testes com CLIs reais (`#[ignore]`): não executados, por design. Exigem CLI instalada e autenticada, e podem gastar tokens do modelo.

## 8. Alterações feitas nesta sessão

Branch `worktree-oss-readiness`, a partir de `4de70cb`. **Nada foi commitado.** Arquivos em `C:\Users\artur\Projects\Cortex\Cortex-Core\.claude\worktrees\oss-readiness`.

Criados:

- `OPEN_SOURCE_READINESS.md` (este arquivo)
- `third_party/ccswap/LICENSE`: cópia do arquivo MIT do ccswap, para o build e a atribuição (ver 6.8). Não rastreado; falta `git add`.
- `CONTRIBUTING.md`: requisitos reais, comandos de `docs/installation.md` e `docs/development.md`, regras de camadas, CI, dependências.
- `CODE_OF_CONDUCT.md`: referência ao Contributor Covenant 2.1, com contato pendente.
- `SECURITY.md`: canal privado pelo GitHub (a ativar), modelo de segurança resumido, política de segredos.
- `SUPPORT.md`
- `TRADEMARK.md`: **rascunho**, sem aprovação.
- `.github/ISSUE_TEMPLATE/bug_report.md`, `feature_request.md`, `config.yml`
- `.github/PULL_REQUEST_TEMPLATE.md`

Modificados:

- `README.md`: a frase sobre CI estava errada (dizia que só `windows-installer.yml` existe e que nada roda em PR). Corrigida. Acrescentadas as seções Contributing, Roadmap, License and trademark.
- `docs/development.md`: mesma correção na seção de CI.
- `.gitignore`: regras para `.env` (com exceção de `.env.example`), `.claude/worktrees/` e `*.bak`.

Não alterado de propósito:

- Nenhum arquivo de código. `Cargo.toml` continua com `license = "UNLICENSED"` e `publish = false`.
- Nenhum `LICENSE`.
- Nenhum workflow novo. Não adicionei gate de formatação nem de clippy, porque ambos falham hoje (6.6).

## 9. Decisões que dependem de pessoa responsável

1. **Licença.** Escolher a licença (a intenção registrada é Apache-2.0) e confirmar que o titular dos direitos pode concedê-la sobre todo o código. Antes disso, não adicionar `LICENSE`.
2. **Histórico.** Autorizar, ou não, a reescrita do histórico para remover `apps/commercial/`, `graphify-out/`, `graft/`, `research/orca-reverse-engineering/` e os caminhos pessoais. Essa ação é irreversível para os forks existentes e altera todos os hashes.
3. **Orca.** Remover `research/orca-reverse-engineering/` do repositório público, ou manter após revisão jurídica.
4. **`apps/commercial`.** Manter fora do repositório público (recomendado até confirmar licenças de Remotion, fundos e skills).
5. **`Planning/`, `comandos/`, `CLAUDE.md`, `docs/qa/`.** Publicar ou não.
6. **Infraestrutura.** Confirmar o host `cortex-ai.pntr.dev`, substituir o host de túnel pessoal, confirmar RLS do Supabase para a chave publicável, e decidir se a URL do beta fica no código ou em configuração.
7. **Versão.** Escolher a fonte de verdade (0.2.0 de release, 1.5.0 de workspace ou 0.0.0 do Tauri).
8. **CLI `cortex`.** Confirmar se existe e corrigir o README ou o `development.md`.
9. **Contatos.** Contato de conduta (`CODE_OF_CONDUCT.md`), contato de marca (`TRADEMARK.md`) e canal de segurança (`SECURITY.md`). Ativar "Private vulnerability reporting" nas configurações do repositório.
10. **Idioma** da documentação pública.
11. **Formatação.** Autorizar o commit único de `cargo fmt` (60 arquivos) quando a árvore estiver limpa.
12. **Fonte de financiamento.** `.github/FUNDING.yml` não foi criado, porque não há informação real de financiamento no repositório.
13. **Contribuições.** Escolher DCO, CLA ou nada, antes de aceitar PRs externos.
14. **Visibilidade e publicação.** Nenhuma alteração de visibilidade ou publicação foi feita; continua decisão sua.

## 10. Percentual estimado de preparação

Critério objetivo: 21 itens com peso 0, 0,5 ou 1, somados e divididos por 21. Itens:

| # | Item | Pontos |
| --- | --- | --- |
| 1 | LICENSE publicada e compatível | 0 |
| 2 | README factual e completo | 0,5 (contradições de versão e CLI) |
| 3 | CONTRIBUTING | 1 |
| 4 | CODE_OF_CONDUCT | 0,5 (contato pendente) |
| 5 | SECURITY | 0,5 (canal pendente) |
| 6 | SUPPORT | 1 |
| 7 | Templates de issue | 1 |
| 8 | Template de PR | 1 |
| 9 | CI roda em PR (build e testes) | 0,5 (existe, mas o `HEAD` não compila num clone limpo, ver 6.8) |
| 10 | Gate de formatação e lint | 0 |
| 11 | Varredura de segredos (padrões) | 0,5 (sem ferramenta dedicada) |
| 12 | Histórico sem material privado ou de terceiros | 0 |
| 13 | Sem dados pessoais e infraestrutura interna | 0 |
| 14 | Licenças de dependências verificadas e compatíveis | 1 |
| 15 | Proveniência de assets, skills e fontes | 0 |
| 16 | Builds reprodutíveis (lockfiles, `--locked`) | 0,5 (lockfiles presentes; clone limpo não compila, ver 6.8) |
| 17 | Testes do commit base passando | 0 (UI passa; Rust não concluiu, ver seção 7) |
| 18 | Instalação documentada com comandos reais | 1 |
| 19 | Política de marca separada da licença | 0,5 (rascunho) |
| 20 | Documentação sem contradições | 0,5 |
| 21 | Decisões humanas identificadas e registradas | 1 |

Total: 11 de 21, ou 52%. Este número estima preparação, não qualidade do produto. Os itens 1, 12, 13 e 15 são os que mais pesam para publicar.

## 11. Plano de abertura para a comunidade

Pré-requisitos, na ordem: decisões 1 a 4 da seção 9; `third_party/ccswap/LICENSE` commitado e build do clone limpo verificado; formatação em commit isolado; `cargo clippy` com resultado conhecido; `THIRD_PARTY_NOTICES`; ativação do canal de segurança; ativação de Issues e Discussions; labels (`bug`, `enhancement`, `good first issue`, `documentation`).

Primeiros problemas para contribuidores externos, a partir dos achados desta auditoria: contraste de versões no README; tradução de ADRs ou de um resumo em inglês; verificação dos testes de UI de `apps/desktop/ui` em ambiente limpo; documentação de adapters Kilo, Cursor e Antigravity.

Não há estratégia de crescimento baseada em números. Nenhum número de usuários, estrelas ou downloads é usado aqui.

## 12. Diferenciais técnicos (verificáveis no código)

- Arquitetura em camadas com regras verificadas por teste (`cortex-bootstrap/tests/architecture.rs`), e nenhuma string específica de CLI fora dos adapters.
- Ciclo de vida de agente com máquina de estados explícita e documentada (`cortex-domain/src/lifecycle.rs`).
- Gerenciamento de processos com Job Objects e ConPTY, incluindo encerramento da árvore de processos.
- Servidor MCP local com token e OAuth 2.1 para clientes remotos, com aprovação na janela.
- Barramento de mensagens entre agentes e entrega de tarefas entre agentes.
- Dados mantidos no diretório local do usuário, em JSON com escrita atômica.

## 13. Relação com o ecossistema de agentes

O Cortex não substitui Claude Code, Codex ou OpenCode. Ele coordena essas ferramentas: usa o modo de linha de comando de cada uma, e a autenticação continua com cada CLI, como diz o README. Essa relação depende de contratos externos (formatos de saída e protocolos das CLIs), que mudam. Por isso os adapters são isolados em crates próprios.

## 14. Pendências para candidatura ao Claude for OSS

Os critérios exatos do programa não foram verificados nesta sessão. Pendências gerais que qualquer avaliação deve encontrar resolvidas:

1. Licença publicada, com `THIRD_PARTY_NOTICES`.
2. Histórico limpo de material privado, comercial ou de terceiros, com decisão registrada.
3. Nenhum dado pessoal ou caminho local no repositório público.
4. Versões e documentação consistentes.
5. CI com testes em PR e gate de formatação.
6. Canais de segurança e de conduta ativos.
7. Proveniência de assets e skills verificada.
8. Declaração de uso de IA no processo de desenvolvimento, se o programa exigir (a verificar).

## 15. Checklist antes da publicação

- [ ] `third_party/ccswap/LICENSE` commitado; clone limpo compila (`cargo build -p cortex-desktop` após `npm run build`)
- [ ] Licença decidida e `LICENSE` adicionado
- [ ] `THIRD_PARTY_NOTICES` gerado
- [ ] Histórico reescrito (ou aceito como está, por decisão registrada), com cópia de segurança
- [ ] `apps/commercial/`, `research/orca-reverse-engineering/`, `graphify-out/`, `graft/` tratados
- [ ] `.git_broken_backup`, `*.bak` e caminhos pessoais removidos
- [ ] `apps/desktop/ui/.env` removido do índice
- [ ] Varredura de segredos com ferramenta dedicada sobre o histórico completo
- [ ] Políticas RLS do Supabase verificadas
- [ ] Hosts de infraestrutura pessoal substituídos
- [ ] Versão unificada
- [ ] CLI `cortex`: documentação corrigida
- [ ] `cargo fmt` aplicado em commit isolado e gate ativado
- [ ] `cargo clippy` com resultado conhecido
- [ ] `cargo audit` e `npm audit` executados
- [ ] Testes de UI executados em ambiente limpo
- [ ] Canal de segurança ativado no GitHub
- [ ] Contatos de conduta e marca definidos
- [ ] `TRADEMARK.md` aprovado
- [ ] Decisões da seção 9 registradas
- [ ] Aprovação explícita do responsável para publicar

# ADR 0007 — Landing page pública: projeto estático separado em `apps/landing`

- **Status:** aceito (antecipação da Sessão 15, por prioridade do usuário)
- **Data:** 2026-10-07
- **Contexto:** o usuário pediu uma landing page pública antes das próximas sessões do TODO (S5.1, V1.5). O produto é um app desktop Windows (Tauri + React) em desenvolvimento inicial: só o runtime Claude Code existe, não há release nem remote Git, e o projeto será privado (`Cargo.toml`: `UNLICENSED`). A página precisa ser hospedável na Vercel sem entrar no instalador nem alterar o Core, a UI ou o Cargo workspace.

## Decisões (confirmadas com o usuário)

1. **Projeto separado `apps/landing`** (Vite, HTML/CSS/JS puro, sem React). Dependências: `vite` e `@fontsource/inter` / `@fontsource/jetbrains-mono`, as mesmas já usadas pela UI do app. Nenhuma dependência nova no app nem no workspace Rust. Alternativas descartadas: segunda entrada em `apps/desktop/ui` (misturaria site público e pacote do app, e instalaria todas as deps do app no deploy) e rota no bundle do app (o app Tauri não tem roteador e a página iria dentro do instalador).
2. **Identidade reutilizada, não copiada:** `tokens.css` e `logo.png` vêm de `apps/desktop/ui/src` por alias Vite (`@cortex-ui`). A logo entra por CSS `background`, porque o Vite não resolve alias em atributos do HTML. O favicon é uma cópia de `src-tauri/icons/icon.ico`.
3. **Visual do produto = screenshots da UI real** (mesmos componentes e CSS do app) sobre o `FakeCore` de teste, com legenda "example data". As saídas de exemplo são análise somente leitura, coerente com o modo estruturado (que nega ações que exigem aprovação). Nenhum caminho local nem usuário aparece. Os PNGs estão em `apps/landing/src/assets` e `public/og.png`; para refazê-los, renderizar a UI com um harness temporário (não versionado) e capturar com o Edge headless.
4. **CTAs só com âncoras internas.** Não há download nem contato publicados, então a página não os inventa. O projeto é privado: a página não menciona código-fonte, repositório nem licença (removidos a pedido do usuário em 2026-10-07).
5. **Regra de conteúdo:** toda afirmação sobre o produto tem prova no repositório e é classificada como Available, In progress ou Planned. Gemini CLI não aparece porque só consta no Plan como futuro opcional. Edit/remove de agentes aparece como In progress: o Core suporta, os controles da UI não estão ligados.

## Hospedagem

`vercel.json` na raiz usa o modo Services da Vercel com um único serviço, `landing` (`root: apps/landing`, framework Vite), exposto por um rewrite catch-all. O Root Directory do projeto Vercel deve ser a raiz do repositório. `apps/desktop/src-tauri` (app Tauri/Rust) e `apps/desktop/ui` (frontend que depende do IPC do Tauri) ficam de fora de propósito: todo serviço é construído, e nenhum dos dois é um serviço web. Não há chamadas entre serviços, então não há bindings.

Validado: o esquema foi aceito e o `vercel dev` detectou `landing [Vite]`. Não validado: o build remoto, porque a documentação não diz se o build de um serviço enxerga arquivos fora do seu `root` (a landing importa `apps/desktop/ui/src`), e o `vercel dev -L` falha no Windows ao passar `$PORT` literal ao Vite. `cortex.vercel.app` também não foi verificado (a conexão Vercel desta sessão não lista times nem projetos). Nada foi publicado.

## Manutenção

Ao concluir uma sessão do TODO que muda o estado do produto (runtime novo, terminal validado, release), atualizar as listas Available/Planned em `apps/landing/index.html` e os screenshots. A S15 continua `[ ]` no TODO: faltam os links para documentação e instalação (S14).

## Revisão de 2026-10-13: página refeita sobre o produto real

A página tinha ficado para trás do produto (Tasks como Planned, terminal "pending validation", screenshots do FakeCore sem Tasks/MCP). Ela foi refeita no mesmo projeto, sem dependência nova e sem mudar o build.

1. **Screenshots do app real, não do FakeCore** (substitui a decisão 3). O `cortex-desktop` rodou com `CORTEX_DATA_DIR` isolado, ambiente sem variáveis `CLAUDE*`/`ANTHROPIC*` herdadas da sessão de desenvolvimento e WebView2 com `--remote-debugging-port`; as imagens saíram por CDP (`Page.captureScreenshot`, 1280×800, DPR 1 e 2, WebP). O projeto é um serviço de exemplo pequeno com dois bugs plantados; as saídas dos agentes e o objetivo de 3 Tasks (Claude Code → Codex e OpenCode em paralelo, enviado por `create_objective` no MCP) são reais, e os tempos da linha do tempo são os das tentativas registradas. A legenda diz "real app, example project". Nenhum caminho com o nome do usuário, cota ou plano da conta aparece.
2. **Imagens em `public/shots/`**, porque o Vite reescreve `img src/srcset` mas não `a href`: o link "abrir em tamanho real" quebraria no build se a imagem estivesse em `src/assets`.
3. **Narrativa:** hero com figura anotada (marcadores 1–5), problema, execução real, runtimes, MCP, arquitetura (seção clara, só com componentes que existem), decisões D-01..D-07 com a falha que cada uma evita, status (Available / Known limits / Planned, datado). As afirmações foram conferidas contra o código e os ADRs 0001–0011 por uma revisão adversarial (frontend, afirmações técnicas, visitante cético); os limites estão na página: diálogo só cria Claude Code, Edit só troca o modo, sem remover agente, modo estruturado só lê e responde, agente de terminal fora de Tasks/MCP, sem planner nem supervisor, resultado de turno cortado em 4.096 caracteres, tokens sem criptografia, tudo para ao fechar a janela, sem medição de memória, só Windows, sem build público. O acesso remoto aparece como verificado só com cliente de teste e URL pública simulada.
4. **Prova no repositório:** `apps/landing/evidence/` guarda o registro da execução (pedido `create_objective`, horários das tentativas, linhas do log do dispatcher, resultados) e o projeto de exemplo, para que tempos e resultados da página sejam conferíveis. Substitui, para essa seção, a regra "Available/In progress/Planned" da decisão 5 pelos rótulos Available / Known limits / Planned.
5. **Redes sociais** (pedido do usuário em 2026-10-13): Instagram, Threads e YouTube do projeto aparecem na nota final do Status e no rodapé, com `rel="me noopener"` e sem os parâmetros de rastreamento dos links de compartilhamento. Continuam sem link: download, repositório e licença (decisão 4).
6. **Sem `canonical` nem `og:url`**, e `og:image` relativo: o domínio nunca foi verificado. Quando houver domínio, voltar com URLs absolutas. O `og.png` é uma composição (título + screenshot real) renderizada com o Edge headless a partir de um HTML temporário, fora do repositório.

Observação do produto feita durante a gravação: o dispatcher despacha as Tasks prontas em sequência numa rodada, e o `send` de um runtime `per_turn` (Codex) inclui o lançamento do processo; por isso a Task do OpenCode começou 4,5 s depois da do Codex. A página mostra o tempo como foi medido.

## Revisão de 2026-10-17: página reconstruída a partir do master prompt

O usuário pediu (`CORTEX_LANDING_PAGE_MASTER_PROMPT.md`) uma página nova do zero, guiada por pesquisa de concorrentes e de público, preservando o backend do beta. Mesmo projeto, mesmo build e nenhuma dependência nova.

1. **Posicionamento.** O público são desenvolvedores no Windows que já usam Claude Code, Codex ou OpenCode. A promessa é "Stop copy-pasting between your coding agents.", porque a pesquisa em discussões públicas de desenvolvedores mostrou o repasse manual de resultados como a dor mais forte e menos resolvida entre fornecedores. O "ver o estado de todos os agentes" já está comoditizado (hooks de tmux, Agent View do Claude Code). O contexto, a matriz de concorrentes (Superset, Conductor, Emdash, Nimbalyst, Warp Agents e Oz, Agent View, Vibe Kanban) e as objeções estão em `.agents/product-marketing.md`.
2. **Estrutura nova:**
   - hero com o painel Orchestrator real;
   - "Today / With Cortex";
   - a execução gravada como quadro de hand-off (barras nas posições registradas, com a linha do resultado indo para as duas tasks dependentes), depois a tela Agents;
   - quatro capacidades;
   - tabela "terminal tabs ou tmux / Agent View / Cortex";
   - "Before you install" (datado);
   - beta com passos ligados à view do formulário;
   - FAQ e rodapé.

   Saíram da página a arquitetura em camadas, as decisões D-01..D-07 e a lista Planned: ficam nos docs e nos ADRs. As âncoras antigas `#run`, `#status`, `#mcp`, `#runtimes` e `#beta` continuam existindo.
3. **Fatos atualizados contra o código:**
   - versão 0.2.0 (só na seção datada);
   - 15 ferramentas MCP (`list_skills`);
   - skills globais;
   - tela Runtimes;
   - nenhum botão de interrupção na janela;
   - EmailJS citado como processador do e-mail do código;
   - setup, desinstalação e instalações pela tela Runtimes ainda não testados numa máquina limpa.

   O `docs/user-guide.md` está desatualizado nas ferramentas e nas skills; a página segue o código e o `docs/reference.md`.
4. **Visual.** Mesmos tokens do app e só Inter, com JetBrains Mono apenas para identificadores, estados e código. O verde fica para ação, foco, estado saudável e a linha do hand-off. Há uma única animação (o quadro, uma vez, desligada com reduced motion e sem JS). Não há gradientes, vidro, cartões repetidos nem rótulos em caixa-alta. Mesmos screenshots reais de 2026-10-13, com a data e a versão na legenda. O `og.png` foi refeito com o novo título.
5. **Beta preservado:**
   - `src/beta.js` não mudou de comportamento: só `init()` passou a aceitar `onView`, para a lista de passos acompanhar o formulário;
   - o CSS novo estiliza as mesmas classes;
   - o botão flutuante "Apply now: Beta tester" ficou como o usuário pediu.

   A capacidade e a versão do instalador não ficam fixas no texto; vêm da API.
6. **Metadados:** `canonical`, `og:url` e `og:image` absolutos em `https://cortex-ai.pntr.dev` (o domínio de produção que a Edge Function aceita). Isso substitui a decisão 6 da revisão anterior.
7. **Testes novos:**
   - `src/page.test.js` cobre o contrato do HTML com `beta.js`, âncoras, links para páginas dos docs e arquivos de `public/`, `alt` e dimensões das imagens, e versão só na seção datada;
   - um teste de `init({ onView })` em `beta.test.js`, com `fetch` substituído.

   O QA no navegador usou um mock local da API (fora do repositório) para todos os estados do formulário, sem tocar a produção.
8. **Analytics:** não havia e não foi adicionado. O funil (pendente, expirado, verificado) pode ser lido em `beta.participants` no servidor; o plano mínimo de eventos está no contexto de marketing.

Riscos encontrados fora do escopo:
- Em produção, `/docs/` e qualquer caminho desconhecido devolvem o HTML da landing: o site de docs não está publicado sob `/docs/`, então os links para os docs (inclusive o do painel de download) caem na própria landing.
- O host injeta `/.webmcp/bridge.js` na página publicada; esse script não está no repositório.
- Não existe página de privacidade nem contato de suporte.

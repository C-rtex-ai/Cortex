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

`cortex.vercel.app` não foi verificado: a conexão Vercel desta sessão não lista times nem projetos. Para publicar, apontar o projeto Vercel para `apps/landing` (Root Directory), com "Include source files outside of the Root Directory" ligado (padrão), pois o build importa arquivos de `apps/desktop/ui/src`. Build `npm run build`, saída `dist`. Nada foi publicado.

## Manutenção

Ao concluir uma sessão do TODO que muda o estado do produto (runtime novo, terminal validado, release), atualizar as listas Available/Planned em `apps/landing/index.html` e os screenshots. A S15 continua `[ ]` no TODO: faltam os links para documentação e instalação (S14).

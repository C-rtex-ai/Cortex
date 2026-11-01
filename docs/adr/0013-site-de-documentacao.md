# ADR 0013 — Site de documentação estático em `apps/docs`

- **Status:** aceito
- **Data:** 2026-10-13
- **Contexto:** o usuário pediu a documentação oficial do Cortex como site estático em inglês, depois da documentação em Markdown (`README.md`, `docs/*.md`) e do instalador 0.1.0 ([ADR 0012](0012-janela-sem-moldura-e-instalador.md)). Pediu interface no estilo Python/FastAPI com as cores e fontes do Cortex, busca sem servidor, uma referência completa de comandos e ferramentas MCP, uma página de releases só com releases reais, o site no `vercel.json` sem publicar nada e a landing ligada aos docs.

## Decisões (confirmadas com o usuário)

1. **Fonte única.** As páginas são geradas no build a partir de `README.md` e `docs/*.md`; nenhum texto de página é escrito à mão no site. As ADRs (em português) ficam fora do site. A lista ordenada de páginas e grupos de navegação fica em `apps/docs/scripts/docs.config.mjs`, e um `docs/*.md` novo que não esteja nela entra no último grupo. O rótulo de cada página vem do seu H1, e um link cujo texto é só o nome do arquivo (`releases.md`) aparece com o título da página de destino.
2. **Uma dependência nova:** `marked` 18.0.14 (devDependency, só no build, versão de 2026-09-22). As demais (`vite`, `@fontsource/inter`, `@fontsource/jetbrains-mono`) repetem as da landing. Tokens, logo e fontes entram pelo alias `@cortex-ui`, como na landing ([ADR 0007](0007-landing-page.md)), sem cópia. Só o favicon é copiado de `src-tauri/icons/icon.ico` para a saída gerada.
3. **Código monocromático,** sem realce de sintaxe: a paleta aprovada não tem cores de sintaxe, e a skill de interface proíbe cores de destaque aleatórias. Cada bloco tem rótulo de linguagem e botão Copy (Clipboard API), anunciado por `aria-live`.
4. **Avisos no formato de alerta do GitHub** (`> [!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`, `[!CAUTION]`). Viram caixas com rótulo de texto no site e continuam legíveis no GitHub. Nota usa o verde dos tokens, e aviso usa `--failure`.
5. **Busca embutida,** sem biblioteca. O build grava `search-index.json` com uma entrada por seção: página, título, âncora e texto. ~120 linhas de JS exigem todos os termos, pesam título e cabeçalho acima do corpo e mostram um trecho com os termos marcados. O índice só é baixado na primeira abertura, relativo à URL da página. A busca abre pelo botão, por `/` e por Ctrl+K / Cmd+K, num `<dialog>` modal. Esc é tratado explicitamente, porque o Chromium pode engolir o primeiro Esc de um diálogo aberto pelo teclado.
6. **Referência de comandos e drift test.** `docs/reference.md` reúne os comandos de desenvolvimento, build, teste e instalador, as 14 ferramentas MCP com parâmetros (do `inputSchema` de `catalog()` em `crates/cortex-mcp/src/tools.rs`) e retornos (dos helpers de DTO), e as ações da interface. Diz explicitamente que não há CLI (S13 pendente). O teste `tools::reference_docs` (`cargo test -p cortex-mcp`) falha quando alguma ferramenta não tem `### <nome>` ou quando algum parâmetro, inclusive os aninhados, não tem linha de tabela na sua seção. O retorno não tem schema e por isso não é coberto pelo teste.
7. **Releases separadas do empacotamento.** `docs/release.md` explica versionamento, build, assinatura e validação. `docs/releases.md` lista só os builds produzidos como instalador, hoje só a 0.1.0, com artefato, tamanho, SHA-256, requisitos e limitações. Marcos do TODO não são releases.
8. **Links para arquivos que não são páginas** (`docs/adr/*`, `Planning/*`, código) viram texto de caminho, sem link. O repositório é privado, e o site nunca aponta para o GitHub.
9. **Implantação:** `base: "./"` e páginas planas, para o mesmo build servir na raiz e em `/docs/`. O `vercel.json` ganhou o serviço `docs` (`root: apps/docs`, Vite) e uma rewrite `/docs/:path*` para esse serviço com `path: "/:path*"`, antes do catch-all da landing. Há também um redirect `/docs` → `/docs/`, porque as URLs relativas precisam da barra final. A landing linka `/docs/` no menu, no menu móvel, no rodapé e na lista de estado.

## Validação

- `npm run build` e `npm run check` em `apps/docs`: 7 páginas, 337 referências locais e 100 entradas de busca. Todo link, asset e âncora local resolve, nenhum link termina em `.md` e toda entrada de busca aponta para uma seção existente. O `check` falha quando se injetam link `.md`, âncora inexistente, arquivo ausente ou script externo.
- O `vercel.json` foi conferido contra o schema publicado: `services`, `redirects`, `rewrites` e `destination.service`/`path` existem. A landing continua compilando, com 5 links para `/docs/`.
- Navegador (painel do app, preview do `dist`):
  - Desktop 1440×900: nav fixa, "On this page" com scroll-spy e anterior/próxima.
  - Busca com Ctrl+K e com `/` ("cancel task" dá 15 resultados, com `cancel_task` primeiro); as setas movem `aria-activedescendant`, Enter abre `reference.html#cancel_task` com o título abaixo da barra, e Esc fecha.
  - Botão Copy mostra "Copied", e as caixas Note/Warning aparecem.
  - Celular 375×812: sem rolagem horizontal, tabela com rolagem própria e gaveta com `aria-expanded`, fechada por Esc com o foco de volta no Menu.
  - Sem erros no console.

## Não verificado

- Roteamento real na Vercel. Não se sabe se o serviço estático `docs` serve o caminho reescrito, nem se o build remoto enxerga arquivos fora de `apps/docs` (o gerador lê `../../README.md`, `../../docs` e `../desktop/ui/src`). É a mesma dúvida registrada no ADR 0007. Nada foi publicado.
- O link `/docs/` da landing só foi conferido no HTML: o servidor local da landing não roteia para o serviço de docs.

## Revisão de 2026-11-01: um único build, sem Services

- **Implantação.** O serviço `docs` com Services saiu. A landing passa a ser o único projeto no Cloudflare Pages: root directory `apps/landing`, build `npm run build`, saída `dist`. `apps/landing/scripts/build-docs.mjs` instala as dependências de `apps/docs` quando faltam, roda o build e a checagem, e copia o resultado para `dist/docs`; `cortex-ai.pntr.dev/` e `cortex-ai.pntr.dev/docs/` saem do mesmo build e do mesmo domínio. `public/_redirects` manda `/docs` para `/docs/` (301) e serve a landing em `/home` (200). O `vercel.json` que existia antes foi removido: o host é o Cloudflare, que não o lê.
- **Só páginas aprovadas.** O gerador não acrescenta mais `docs/*.md` ao site. Só as páginas de `docs.config.mjs` são publicadas. `docs/QA_REPORT.md` e `docs/ux-audit.md` são documentos internos, e antes saíam no site.
- **Falha no primeiro deploy (Cloudflare, commit `e51ef18`).** O host instalava só as dependências de `apps/landing`, e `generate.mjs` não achava `marked`, que é de `apps/docs`. Corrigido com a instalação em `build-docs.mjs`; reproduzido localmente com `apps/docs/node_modules` removido, e o build limpo passou.
- **Não verificado.** O build remoto no Cloudflare e as regras de `_redirects` não puderam ser testados daqui. Localmente, `apps/landing/dist` foi servido sem fallback, e `/`, `/docs/` e os assets da documentação respondem, e `/docs` redireciona para `/docs/` (301 no servidor de teste, como em `_redirects`); `/docs/QA_REPORT.html` e `/docs/ux-audit.html` dão 404. `apps/docs` passou em `npm run check` (7 páginas, 407 referências locais); a landing passou em `npm test` (85 testes).

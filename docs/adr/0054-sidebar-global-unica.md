# ADR 0054 — Sidebar global única

- **Estado:** aceito, 2026-11-25 (WIT-49). Substitui a parte de layout do [ADR 0044](0044-arquitetura-de-navegacao-em-cinco-areas.md): as áreas, as páginas, a rota e os badges continuam iguais.

## Contexto

O ADR 0044 usava duas barras: a das áreas (200 px) e, ao lado, a das páginas da área atual (176 px). A pessoa via só as páginas de uma área por vez, e as duas barras ocupavam 376 px.

## Decisão

1. Uma sidebar (224 px) lista os seis grupos. Cada grupo mostra as suas páginas dentro dela. A segunda barra (`PageNav`) foi removida.
2. Clicar num grupo só abre ou fecha. A página muda apenas quando se escolhe uma página. Um grupo de uma página (Chats) é a própria página.
3. Os grupos abrem de forma independente: abrir um não fecha outro, para nada saltar sob o ponteiro. O grupo da página atual abre sozinho.
4. Grupos abertos (`cortex.nav.groups`) e sidebar recolhida (`cortex.sidebar`) ficam no `localStorage`. A rota continua por janela, como no ADR 0044.
5. Recolhida, ou abaixo de 900 px, a sidebar é uma faixa de 48 px. Um grupo abre as suas páginas num menu ao lado do ícone.
6. Settings passou do rodapé para o fim da lista de grupos. O rodapé tem Feedback, Restore e Collapse numa linha, depois Workspace e conta, também na faixa.
7. Teclado: setas, Home e End percorrem a lista; direita e esquerda abrem e fecham; Escape fecha o menu da faixa; `Ctrl+B` recolhe. O `Ctrl+B` não age em campos, terminais ou diálogos.
8. A contagem de pendências aparece uma vez: na página quando o grupo está aberto, no grupo quando está fechado.
9. O cabeçalho mostra `Grupo / Página` quando o grupo tem mais de uma página.

## Magic UI

O [Magic UI](https://magicui.design/) distribui componentes em Tailwind e Motion. A UI usa CSS Modules, então nenhuma dependência nem código dele entrou. Duas ideias foram refeitas em CSS: a árvore expansível (File Tree) para os grupos e a entrada suave de conteúdo (Blur Fade, sem desfoque) para as páginas. Os efeitos decorativos ficaram de fora.

## Consequências

- A página ganhou 152 px de largura nas áreas com mais de uma página.
- Ir a uma página de um grupo fechado custa dois cliques na primeira vez e um depois.
- "Voltar à última página da área" deixou de existir: todas as páginas dos grupos abertos estão a um clique.
- A lista de chats da página Chats continua: é conteúdo da página, não navegação do app.

# Atalhos locais (Windows)

Scripts de conveniência do mantenedor, para rodar num clone local.
Nenhum deles é necessário para usar ou contribuir com o Cortex — os
caminhos suportados estão em `docs/installation.md` e
`docs/development.md`. Leia o script antes de rodar: vários instalam
dependências, compilam ou mexem no clone.

| Script | O que faz |
| --- | --- |
| `abrir-cortex.bat [release]` | Builda a UI e o host Tauri e abre o Cortex (delega para `../Start.bat`). |
| `abrir-landing.bat` | `npm install` se faltar, depois o dev server da landing com `--open`. |
| `abrir-documentacao.bat` | `npm install` se faltar, depois o dev server do site de docs com `--open`. |
| `abrir-hyperframes.bat` | Cria (via `npx hyperframes init`, baixa o pacote) ou abre o estúdio HyperFrames do anúncio em `apps/commercial/hyperframes/anuncio`, porta 3002. |
| `gerar-instalador.bat` | `npm ci` na UI, `npm run installer` e imprime o SHA-256 do `*-setup.exe` mais recente. Não assina. |
| `instalar-ultima-versao.bat` | Fast-forward deste clone para `origin/main` (exige branch `main`), gera o instalador, faz backup da pasta de dados (`CORTEX_DATA_DIR` ou `%LOCALAPPDATA%\Cortex`) e instala; no fim pergunta se apaga o backup. |
| `commitar-e-enviar-main.bat [mensagem]` | **Cuidado:** `git add -A` (tudo que não estiver ignorado entra, sem revisão do diff), commit, `git pull --rebase origin main` e `git push origin main`. Não roda teste nenhum. Confira `git status` antes. |

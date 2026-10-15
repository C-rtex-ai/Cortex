# ADR 0012 — Janela sem moldura no Windows e primeiro instalador (0.1.0)

- **Status:** aceito (antecipa parte da Sessão 14, por pedido do usuário)
- **Data:** 2026-10-13
- **Contexto:** o usuário pediu, em ordem estrita, (1) tirar a moldura nativa do Windows para a interface ocupar a janela inteira, (2) documentação fiel ao código (`README.md`, `docs/installation.md`, `docs/development.md`, `docs/user-guide.md`, `docs/release.md`) e (3) o primeiro instalador distribuível. O app é Tauri 2.11 (crate `tauri` 2.11.6) + React; antes desta mudança a janela tinha a barra de título nativa e `bundle.active` era `false`.

## Decisões (confirmadas com o usuário)

1. **Sem moldura só no Windows, pela configuração por plataforma do Tauri.** `apps/desktop/src-tauri/tauri.windows.conf.json` repete a janela com `decorations: false`, `minWidth: 800` e `minHeight: 500`. A configuração por plataforma é mesclada por JSON Merge Patch, que substitui arrays inteiros, por isso a janela inteira é repetida. O tamanho mínimo existe porque, sem moldura, nada impede a janela de ficar estreita a ponto de empurrar os botões da janela para fora da tela. A UI pergunta ao host `isDecorated()` e só desenha os botões quando não há moldura, então outras plataformas ficam com a moldura nativa e sem botões duplicados.
2. **Barra de título fundida aos headers de 40px** (escolha do usuário; a recomendação era uma faixa de 32px de largura total). A linha da marca na sidebar, o header da tela e o header do painel direito têm `data-tauri-drag-region="deep"`. O script de arrasto do próprio Tauri ignora botões, abas, campos e qualquer elemento clicável, e o duplo clique maximiza ou restaura. Minimizar, maximizar/restaurar e fechar (40×40, com `aria-label` e `title`) ficam no fim do header mais à direita: o do painel quando ele está aberto, senão o da tela. O splash tem barra própria, porque cobre os headers. Com um diálogo aberto, os botões ficam acima do backdrop (`z-index` 60 > 50) e uma faixa de 40px no backdrop continua arrastando a janela.
3. **Redimensionamento nativo, sem hack.** O Tauri 2.11 já trata janelas sem moldura no Windows. Esquerda, direita, base e cantos usam as bordas invisíveis do próprio Windows, como numa janela nativa do Windows 11, e o topo usa a faixa `TAURI_DRAG_RESIZE_BORDERS` do Tauri. Maximizar respeita a área de trabalho, sem cobrir a barra de tarefas.
4. **Fronteira da UI preservada.** A interface `DesktopWindow` fica em `api/client.ts` e a implementação em `api/tauriClient.ts`, único arquivo autorizado a importar `@tauri-apps/api` (`test/architecture.test.ts`). `state/DesktopWindowProvider.tsx` consulta a moldura uma vez e acompanha o estado maximizado com uma única inscrição, e `components/WindowControls.tsx` desenha os botões. A capability `default.json` ganhou só as permissões de janela usadas.
5. **Instalador NSIS por usuário** (escolha do usuário). `bundle` em `tauri.conf.json` tem alvo `nsis`, `installMode: "currentUser"`, publisher `Cortex` e o ícone existente; a versão vem do `Cargo.toml` (`0.1.0`). Não requer administrador e gera atalho no Menu Iniciar, atalho opcional na área de trabalho e entrada em Configurações → Apps.
6. **Pasta de instalação = diretório de dados.** O padrão do template NSIS do Tauri para instalação por usuário é `$LOCALAPPDATA\${PRODUCTNAME}` = `%LOCALAPPDATA%\Cortex`, que também é o diretório de dados do Core. O script gerado foi conferido: o desinstalador apaga só `cortex-desktop.exe` e `uninstall.exe` e faz `RMDir` não recursivo. A opção "Delete the application data" remove só `%APPDATA%\dev.cortex.desktop` e `%LOCALAPPDATA%\dev.cortex.desktop` (perfil do WebView2). Os dados do Cortex sobrevivem. Alternativas descartadas: instalação por máquina (UAC em instalar e desinstalar), template NSIS próprio (copiar ~1000 linhas para mudar uma) e mudar o diretório de dados (quebraria instalações existentes).
7. **Tauri CLI como devDependency** (`@tauri-apps/cli` 2.12.0 em `apps/desktop/ui`, versão de 2026-09-26) e o script `npm run installer` (`cd .. && tauri build`). `beforeBuildCommand` reconstrói a UI; o `cwd` do hook é relativo a `src-tauri`, por isso é `../ui`.
8. **`@tauri-apps/api` fixado em `~2.11.1`.** Ele estava em 2.12.1 contra o crate 2.11.6, e o `tauri build` recusa major.minor diferentes. A opção conservadora foi alinhar o pacote JS ao runtime Rust já testado, e não atualizar o runtime no meio da release. Os dois devem ser atualizados juntos.
9. **Sem assinatura de código e WebView2 por bootstrapper.** Não há certificado e nenhum serviço de assinatura foi introduzido. `webviewInstallMode` fica no padrão `downloadBootstrapper`: o setup baixa o WebView2 só quando falta. O pacote contém apenas `cortex-desktop.exe` (o loader do WebView2 é ligado estaticamente) e o desinstalador; nada de configuração, `.env` ou credenciais.

## Validação

- UI: `tsc --noEmit`, 368/368 testes (incluindo `windowControls.test.tsx` e o mapeamento em `tauriClient.test.ts`) e `vite build`. Host: `cargo clippy -p cortex-desktop --all-targets -D warnings` e 33/33 testes.
- Janela real, por script (CDP para o DOM e Win32 para a janela, sem mouse), no debug e no binário release empacotado: 30/30.
  - Sem barra de título nativa: a área cliente é a janela visível inteira.
  - Botões no canto superior direito, que migram para o header da tela quando o painel some.
  - Maximizar ocupa exatamente a área de trabalho, Restaurar volta ao tamanho anterior, duplo clique no header maximiza e restaura, e duplo clique numa aba não maximiza.
  - Minimizar funciona.
  - As quatro telas mantêm a faixa de arrasto, e com um diálogo aberto o Fechar continua no topo.
  - Sem erros no console.
- Hit-test real das bordas: as 8 zonas de redimensionamento devolvem `HTLEFT`…`HTBOTTOMRIGHT`.
- Fechar pelo botão encerra o Core em ordem (`core.draining`, `core.stopped`, `mcp.stopped`).
- Fluxo de agente no binário release empacotado, com diretório de dados isolado, 8/8: projeto, agente Claude Code estruturado com `haiku`, Start até READY com o processo listado, um turno respondido, Stop até STOPPED e nenhum processo restante.
- Teste manual do usuário (2026-10-13): a janela sem moldura funcionou com o mouse real (arrastar, redimensionar e os botões da janela).
- Artefato `target\release\bundle\nsis\Cortex_0.1.0_x64-setup.exe`: 3.097.507 bytes, PE (`MZ`), `NotSigned`, ProductName Cortex 0.1.0, SHA-256 em `docs/release.md`.

## Não verificado

- Executar o setup, os atalhos instalados, a atualização sobre uma instalação existente e a desinstalação. O usuário fica com esses testes manuais (roteiro em `docs/release.md`).
- Snap Layouts do Windows 11 ao pairar sobre o maximizar: o botão é HTML, não `HTMAXBUTTON`, então o menu de layouts não deve aparecer. Win+setas e o menu de sistema (Alt+Espaço) não foram testados.
- `cargo fmt --all --check` acusa `crates/cortex-bootstrap/tests/orchestration.rs:120`, arquivo não versionado de outra sessão, que ficou intocado.

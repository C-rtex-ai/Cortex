# ADR 0017 — Troca de workspace: o Core reinicia em outro diretório de dados, e cada um guarda seus Agents

- **Status:** aceito
- **Data:** 2026-10-17
- **Contexto:** o `WORKSPACE` do rodapé da sidebar é o diretório de dados do Core (ADR 0004 §4), escolhido no boot pela opção explícita, por `CORTEX_DATA_DIR` ou pelo padrão `%LOCALAPPDATA%\Cortex` (ADR 0001), e possuído por uma instância só, com um lock de arquivo (Plan §47.13). Tudo que o Core persiste fica nele: `agents.json`, `projects.json`, `objectives.json`, `config.json`, `mcp.json` (token MCP), `mcp_oauth.json`, `skills.json` e `skills/`, `setup.json`, `hooks.json`, `behaviors.json`, `processes.json` e `logs/`. Não havia como trocá-lo pela interface. O pedido foi um botão para trocar de workspace "mantendo os Agents do workspace anterior".

## Decisões (confirmadas com o usuário)

1. **Workspaces independentes.** Workspace continua sendo um diretório de dados inteiro. Trocar não copia nem move nada: os Agents (e Projects, Objectives, configuração, token MCP e clientes OAuth) ficam no diretório onde foram criados, e voltar a ele os mostra de novo. Assim a regra "um diretório, uma instância" se mantém e um `agent_id` nunca existe em dois lugares com estados divergentes. Copiar ou mover foram descartados por isso.
2. **O Core reinicia dentro do app.** O host para o Core atual pelo mesmo `RunningCore::shutdown` do fechamento (drain, Agents parados, MCP fechado e aguardado, lock liberado, I-L2) e inicia outro no novo diretório pelo mesmo `start_with` do boot. A janela continua aberta e as views recarregam do novo Core. Reiniciar o processo do app foi descartado: a janela sumiria e reapareceria.
3. **A escolha é lembrada.** `workspaces.json` no diretório padrão (`%LOCALAPPDATA%\Cortex`, onde o instalador também fica, ADR 0012 §6) guarda os workspaces abertos por troca, o mais recente primeiro, até 8. Precedência no boot: opção explícita, `CORTEX_DATA_DIR`, o primeiro de `workspaces.json`, o padrão. Um workspace lembrado que não é uma pasta existente, ou um `workspaces.json` ilegível, deixa o padrão no lugar e é registrado (`workspace.remembered_skipped`). Com `CORTEX_DATA_DIR` definida não há histórico: a troca vale até o app fechar (`remembered: false`, e o diálogo diz isso).
4. **Agents em execução são parados com confirmação.** O diálogo diz quantos Agents rodando vão parar e o botão vira `Stop agents and switch`. O estado deles fica salvo no workspace de origem (`STOPPED`).

## Fluxo da troca (`cortex_bootstrap::switch_workspace`)

1. **Checagem com o Core atual ainda rodando** (`cortex_infrastructure::workspaces::check_switch_target`). Recusa sem parar nada: caminho relativo (`workspace.invalid_path`), o próprio workspace atual (`workspace.already_open`), um arquivo (`workspace.invalid_path`), uma pasta com outro conteúdo e sem `config.json`, como um repositório (`workspace.not_a_workspace`: o Core a encheria de registros), e um workspace que outra instância usa (`instance.already_running`, achado tomando e soltando o lock). Uma pasta que não existe, ou vazia, vira um workspace novo.
2. `workspace.switching` no log do workspace atual; `shutdown` do Core atual.
3. `start_with` no destino. Deu certo: `workspace.switched` no log novo, e o histórico grava o workspace deixado e depois o destino, para que a lista ofereça sempre a volta. Falha ao gravar o histórico é registrada (`workspace.remember_failed`) e não desfaz a troca.
4. O destino não subiu (config inválido, por exemplo): o workspace anterior sobe de novo (`Restored`), com `workspace.switch_failed` no log dele. Se nem ele subir, nenhum Core roda (`Failed`) e a janela mostra o erro de startup, como no boot.

Quem chama recebe `WorkspaceSwitch::{Refused, Switched, Restored, NotStopped, Failed}`. Só `Refused` deixa o Core atual intacto; nos outros casos ele está parado e só serve para ser descartado.

## Host

- `CoreState` passou a guardar o Core atual em `RwLock` e a ser clonável: `main` desliga, no `Exit`, o Core que roda naquela hora, e não o do boot. Um mutex atravessa a troca inteira e o shutdown final, então os dois não se sobrepõem, e depois do shutdown nenhuma troca começa (`workspace.closing`).
- O bridge de eventos continua inscrito no Core antigo durante o shutdown, e a janela vê seus Agents pararem. Depois ele é trocado pelo do Core novo.
- O código de saída continua `FAILURE` quando o app termina sem Core (agora também depois de uma troca `Failed`).

## Contrato IPC (acréscimo ao ADR 0004)

| Comando | Argumentos | Retorno |
|---|---|---|
| `list_workspaces` | — | `{ recent: [{ path, path_display }], remembered }`: os recentes sem o atual |
| `switch_workspace` | `path` (aceita espaços e aspas em volta, como no "Copiar como caminho" do Explorer) | `{ status: CoreStatusDto, error: ErrorDto \| null }` quando o Core mudou; rejeita com o `ErrorDto` da recusa quando nada mudou |

## Interface

- No rodapé da sidebar, a própria linha do caminho é o botão, com o ícone de seletor (duas setas) e hover como o do *account menu*. Nome acessível `Switch workspace: <caminho>` e o caminho completo no `title`. Um botão de texto ao lado deixava ~110 px para o caminho e cortava até o padrão `~\AppData\Local\Cortex`. A `Sidebar` só vira botão quando recebe `onSwitchWorkspace`.
- Diálogo `Switch workspace`: lista dos recentes (clique preenche o campo), campo `Folder` com um texto curto dizendo que cada workspace tem seus próprios agents, projects e settings, aviso de Agents em execução, erro da recusa no próprio diálogo e `Switching…` enquanto o host trabalha, com `Cancel` e `Esc` bloqueados nesse tempo. Sem seletor nativo de pasta: seria a dependência `tauri-plugin-dialog` só para isso, e o campo de pasta do Project já é texto.
- `WorkspaceProvider` fica acima das views de um Core. Depois de uma troca, o gate de status do `App` recomeça (`reload`), as views desmontam e montam de novo com o Core novo. Se o destino não subiu, o diálogo reabre com o erro e o texto "Could not open … This workspace runs again."

## Consequências

- O token MCP e os clientes OAuth são por workspace: um cliente MCP configurado em um workspace não autentica em outro.
- Skills globais, hooks e behaviors também são por workspace, porque ficam no diretório de dados.
- `setup.json` também: um workspace novo abre na tela de primeira execução dos CLIs (Runtimes), como uma instalação nova.
- Um workspace lembrado que falha ao iniciar por outro motivo (config inválido, outra instância nele) mostra o erro de startup, como o padrão já mostrava. A tela de erro ainda não oferece a troca.

## Validação

- `cargo test -p cortex-infrastructure`: histórico (ordem, deduplicação, limite, registro ilegível substituído, pasta criada na primeira troca), comparação de caminhos, alvos aceitos e recusados, precedência do workspace lembrado e queda para o padrão com motivo.
- `cargo test -p cortex-bootstrap --test workspaces` (Core real, runtime falso): cada workspace mantém seus Agents, o Agent que rodava volta `STOPPED`, o histórico lista a volta; recusas deixam o Core e o Agent rodando; destino com config inválido traz o anterior de volta; quando nenhum sobe, nenhum diretório fica travado.
- `cargo test -p cortex-desktop`: troca pelo comando (com aspas), Agents por workspace, bridge reinscrito no Core novo, recusa sem mudança, shutdown de saída desliga o Core da troca e libera os dois diretórios.
- Vitest (`workspace.test.tsx`, `tauriClient.test.ts`): troca e volta pela lista com os Agents de cada workspace, recusa no diálogo sem recarregar, estado `Switching…`, reabertura com a falha, aviso de `CORTEX_DATA_DIR`, botão só com `onSwitchWorkspace`.
- App real (binário debug, janela WebView2 conduzida por CDP, `LOCALAPPDATA` apontado para uma pasta de teste para isolar o padrão e o `workspaces.json`, MCP na mesma porta nos dois workspaces):
  - Agent Claude Code estruturado (`haiku`) iniciado, com `claude.exe` filho do app. O diálogo avisou "1 running agent stops" e trocou em ~1 s.
  - Depois da troca: o `claude.exe` não existia mais, o lock do workspace anterior estava livre e o do novo preso, e a porta MCP foi religada pelo mesmo processo. O novo workspace abriu vazio.
  - Pasta de projeto recusada no diálogo (`workspace.not_a_workspace`), sem mudança.
  - Fechar o app terminou com código 0, os dois locks livres e nenhum `claude.exe`. Reabrir abriu o workspace lembrado.
  - Voltar pela lista de recentes mostrou o Agent `STOPPED`. `workspaces.json` ficou com o atual primeiro.

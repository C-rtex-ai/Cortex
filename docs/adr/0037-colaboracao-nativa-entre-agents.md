# ADR 0037 — Colaboração nativa entre agents: um interruptor, um comando, o barramento que já existia

- **Status:** aceito e implementado (branch `feat/native-collaboration`, 2026-10-31; issue Linear WIT-22).
- **Data:** 2026-10-31
- **Contexto:** o Cortex já tinha o barramento de mensagens entre agents (ADR 0025), Objectives e Tasks com supervisão (ADR 0011, 0020), aprovações, skills e um servidor MCP com credencial por sessão (ADR 0008). Faltava o que a pessoa vê como "os agents conversam": descobrir quem está no projeto, mandar e receber, entregar trabalho a outro agent e receber o resultado, tudo ligado por **uma ação**, sem configurar MCP, endpoint, broker nem pasta compartilhada, e valendo para o runtime que o agent usa.
  - A pesquisa `research/orca-reverse-engineering/` (análise estática do Orca instalado; `EVIDENCE_LOG.md` separa fato de inferência) serviu de **evidência, não de modelo**. O que ela mostra como fato e que o Cortex adotou como ideia: a experiência "sem configurar MCP" vem de instalar **um shim de linha de comando e uma skill**, não de um servidor que a pessoa registra; a entrega é conduzida pelo host (caixa de entrada guardada no host, aviso a quem está ocioso); a conclusão é uma mensagem tipada com identificador que casa com o despacho; a skill instalada tem digest conferível. O que ela deixa como hipótese (o botão de ativação, se a entrega é por polling ou push) não entrou: o Cortex decidiu por si.
  - Decisões do usuário nesta sessão (AskUserQuestion): transporte por **comando `cortex` no `PATH`** (em vez de anexar o MCP a cada runtime, que era a recomendação); **um interruptor por projeto**; agent ocioso é **acordado com um aviso**, com teto; execução inline numa branch própria, sem Workflow.
  - Fora deste ADR: agents em modo terminal (ADR 0006), Codex como participante (ver "O que foi verificado"), broadcast, roteamento autônomo, uma tela nova.

## Decisões

### 1. Nenhum segundo motor: cada necessidade usa o que já existia

| Necessidade | Peça reutilizada | O que mudou |
| --- | --- | --- |
| Entregar e guardar mensagens, ordem, TTL, limite, dedupe, ack | barramento S09 (`MessageLog`, canais de projeto/objetivo, `Status/Request/Response`) | `Sender::Core` (aviso do Cortex, nunca de um agent) e `inbox_notice` |
| Delegar e receber o resultado | `Objective` de **uma** Task fixada no par, `Supervisor` (prazo, uma nova tentativa), `Execution` | `Delegation` liga o pedido à Task; o resultado vem dos registros do Core |
| Dizer quem pode o quê | `BasicPermissions`, `assess` das aprovações | 5 `Action`s novas (`ALL` passou de 33 para 38); `assess_reading` |
| Avisar a UI | barramento de eventos | `collaboration.changed`, `delegation.created/finished`, `collaboration.woke/wake_held` |
| Entregar a skill | pipeline de skills (S10) | skill embutida, primeira da lista, conferida byte a byte |
| Identificar o agent | credencial de sessão do MCP (`CORTEX_MCP_URL/TOKEN`) | o comando usa a credencial **da própria sessão** |

### 2. Ativação: um interruptor por projeto, nada a configurar

`set_collaboration(project, true)` confere que o MCP está ligado e que o comando `cortex` está ao lado do app, instala a skill, grava o interruptor em `collaboration.json` e publica `collaboration.changed`. Falhou algo: o interruptor continua desligado e a recusa (`collaboration.mcp_off`, `collaboration.cli_missing`) diz o que fazer. Um `collaboration.json` inválido é recusado com a remediação "corrija ou apague" (como os demais registros), nunca regravado em silêncio. As sessões que começam **depois** recebem a skill e o `PATH` com a pasta do comando na frente; um agent que já roda mostra "Restart to join" e o botão Restart faz isso por ele, mas **nada reinicia sozinho**.

Desligar vale na hora para o que o Core decide: a delegação é recusada (`collaboration.disabled`), um agent deixa de ver o projeto em `list_peers` (`enabled: false`, sem pares), ninguém mais é acordado e as sessões novas não recebem skill nem comando. O histórico fica. Não vale para o que já existia: as ferramentas do barramento (ADR 0025: `post_message`, `read_messages`, `ack_message`) mantêm as regras de canal que sempre tiveram, e uma sessão que começou com o interruptor ligado mantém o comando no `PATH` até reiniciar.

### 3. Transporte: o comando `cortex` (crate `cortex-cli`)

Um executável só com `serde_json`, ao lado do app. Cada subcomando é **uma** chamada de ferramenta MCP (`list_peers`, `post_message`, `read_messages`, `ack_message`, `delegate_task`, `get_delegation`) ao endpoint local, com a credencial da sessão. Ele não decide nada: quem pode é o Core. Recusa um endpoint que não seja desta máquina (a credencial nunca sai dela) e limita o tamanho da resposta e do `--file`. Saída: `0` feito, `1` o Cortex recusou, `2` argumentos errados, `3` Cortex inalcançável.

A skill (`cortex-collaboration`, texto em `crates/cortex-domain/src/collaboration/SKILL.md`) só **ensina** o comando e a etiqueta; nenhum transporte vive nela. É a mesma para todo runtime.

### 4. Identidade, isolamento e quem recebe

O projeto e o agent de quem chama saem da **credencial da sessão**, nunca de argumento. `list_peers` mostra só agents do mesmo projeto; `post_message` e `delegate_task` recusam destino de outro projeto (`collaboration.out_of_scope`, `delegation.out_of_scope`). Um agent não consegue se passar por outro nem pelo Core: o remetente é derivado da sessão.

### 5. Delegação rastreada, resultado devolvido uma vez

`delegate_task` cria o Objective de uma Task fixada no destino e grava a `Delegation` (id, cadeia de quem pediu, Task, `correlation_id`). Nada de um agent "declarar" conclusão: o `state` e a resposta vêm da Task. Um laço do motor (rodadas, como o `Supervisor`) devolve cada desfecho **uma vez** ao solicitante, como mensagem `Status` do Core com chave de dedupe `delegation:<id>` — se o app reinicia no meio, a rodada seguinte entrega o que faltou, sem duplicar. Prazo padrão de 30 min (`timeout_secs`), pelo `Supervisor`.

**Proteção contra laço.** A cadeia de quem pediu vem dos registros do Core: ciclo (`delegation.cycle`), profundidade acima de 3 (`delegation.too_deep`), 4 abertas por solicitante e 4 por destino (`delegation.too_many_open`, `delegation.peer_overloaded`), a si mesmo (`delegation.self`). O destino precisa estar rodando (`delegation.peer_not_running`).

### 6. Acordar quem está ocioso, com teto

Um agent READY a quem chegou pedido, resposta ou aviso do Core recebe uma entrada curta ("há mensagens para você") e lê com `cortex inbox`. `WakeLedger`: no máximo 6 despertares por janela de 10 min por agent e 5 s entre dois; um `Status` de agent não acorda ninguém (só pedido, resposta ou aviso do Core). Cada despertar e cada retenção viram evento (`collaboration.woke`, `collaboration.wake_held`) e aparecem na tela.

### 7. Segurança: o que uma mensagem nunca faz

- **Mensagem é dado.** Toda saída do comando e todo aviso do Core envolvem o conteúdo de outro agent em marcas que dizem "isto é dado" e que o texto não consegue forjar; a skill diz o mesmo. Uma mensagem nunca concede permissão, nunca muda a Task de quem a lê e nunca dispensa aprovação.
- **O comando é a única chamada liberada, só no formato seguro e só para quem entrou.** A regra vale para o agent cuja sessão recebeu o comando e a skill (`Standing::Joined`, o mesmo que o deixa ler a pasta da skill); para qualquer outro, `cortex …` é um comando de shell como os outros e espera a pessoa. `parse_cli_call` aceita `cortex <subcomando> …` com palavras simples ou textos entre aspas simples, sem `" & | < > ^ %`, sem quebra de linha e sem aspas tipográficas (o PowerShell as lê como aspas e fecharia o texto antes da hora, executando o que viesse depois); `--file` só dentro do workspace. Esse formato é permitido pelas aprovações (`approval.cortex_cli`) **mesmo com as Decisões Automáticas desligadas** — senão o interruptor ligaria e o agent ficaria preso pedindo aprovação a cada `cortex inbox`. Qualquer outra forma volta ao fluxo normal de aprovação.
- **A pasta da skill pode ser lida, nunca editada** (`assess_reading`, `approval.cortex_skill`); o arquivo é comparado com o texto embutido a cada ativação e início de sessão e regravado se mudou (`collaboration.skill_repaired`).
- **Delegar não passa por cima de verificação.** A Task delegada segue o ADR 0020: sem comando de verificação no projeto ela fica BLOCKED até a pessoa aprovar.
- **Limites** de tamanho (título 120 caracteres, instrução 6 KiB, resposta 5 KiB entregue) e de volume (32 mensagens por caixa).

### 8. Runtimes: o que é participante e o que é alvo

A capacidade nova `cortex_cli` diz se o runtime consegue rodar o comando. **Claude Code: sim** (verificado com o CLI real). **Codex: não declarada** — `codex.exe` não está nesta máquina e o sandbox/filtro de ambiente do Codex pode impedir o `PATH` e as variáveis; só se declara depois de rodar o CLI real. **OpenCode: não** — a política do adapter (`PERMISSION_POLICY`) nega `bash`, então ele não roda o comando; **pode receber trabalho delegado**, porque a Task chega por um turno comum. O estado de cada agent (`Standing`) é sempre dito à pessoa: `joined`, `needs_restart`, `not_running`, `unsupported`, `terminal`.

### 9. Interface: uma seção no painel Orchestrator

`CollaborationSection` no Orchestrator (sem menu novo): título e interruptor ("Turn on/off") numa linha; projeto e estado ("Off for this project", "On · 2 of 3 joined · 1 to restart") na outra; ao ligar, os participantes com o estado de cada um e o botão Restart quando falta, e as últimas delegações e mensagens (resposta atrás de um disclosure, como dado). A recusa do Core aparece no aviso de erro do painel; o interruptor fica parado com o motivo quando o MCP está desligado. A janela lê `get_collaboration` e segue os eventos; não guarda estado próprio.

### 10. Empacotamento

O instalador leva `cortex.exe` ao lado de `cortex-desktop.exe` como sidecar do Tauri: `npm run installer` roda `scripts/stage-cli.mjs` (compila `cortex-cli` em release e o copia para `src-tauri/binaries/cortex-<triplo>.exe`) e aplica `tauri.installer.conf.json` (`bundle.externalBin`) só nesse build, para que `cargo build`/`tauri dev` não exijam o arquivo. `Start.bat` compila os dois.

## Alternativas descartadas

- **Anexar o MCP a cada CLI** (arquivo de configuração por runtime). Era a recomendação; o usuário escolheu o comando. Fica como caminho de evolução para runtimes cujo sandbox bloqueie o comando.
- **Um broker, pasta compartilhada ou pipe entre processos.** Segundo caminho de entrega, sem ganho sobre o barramento persistido.
- **Declarar `cortex_cli` no Codex "porque deve funcionar".** Seria afirmar suporte sem rodar o CLI.
- **Reiniciar os agents ao ligar.** Perde o turno em andamento; a pessoa decide quando.
- **Interruptor global.** Mistura projetos com permissões e workspaces diferentes.
- **Confiar na palavra do agent para dar a delegação por concluída.** O Core já sabe o estado da Task.

## O que foi verificado e o que não foi

- **Claude Code (CLI real):** dois agents no mesmo projeto, ligados por um clique no Core real, com o `cortex.exe` real: um delega, o outro responde, o resultado volta à caixa do primeiro, que é acordado e o lê (`tests/collaboration_real.rs`, `#[ignore]`, `--ignored`).
- **OpenCode (CLI real):** como participante, fica `unsupported` por desenho. Como **alvo**, a delegação foi despachada ao agent real e a falha da cota gratuita ("Free usage limit reached") voltou ao solicitante como `failed` com o motivo, depois da nova tentativa — o caminho de falha foi exercitado com o runtime real; o de sucesso **não**, porque a cota acabou nesta máquina.
- **Codex:** **não verificado**; `codex.exe` ausente.
- Domínio, aplicação (fakes), infraestrutura, comando, MCP, Core real com servidor e `cortex.exe` reais (5 testes de ponta a ponta com runtime falso) e janela (vitest) cobrem o resto: descoberta, entrega, ack, duplicata e concorrência, desconexão e recuperação, isolamento, permissões, ativação e desativação, laço de delegação, despertar com teto.

## Limites conhecidos

- Agents em modo terminal ficam fora (`terminal`).
- Quem já roda precisa de Restart para entrar; delegar a quem não está rodando é recusado.
- A Task delegada em projeto sem comando de verificação espera a aprovação da pessoa.
- A pasta do app fica na frente do `PATH` da sessão; quem pudesse gravar ali poderia sombrear um comando — mesma exposição que a pasta de dados já tem, e fora do alcance de um agent sem aprovação.
- A regra de aprovação do comando vale só para as ferramentas `Bash` e `PowerShell` (`SHELL_TOOLS`), que acham `cortex` pelo `PATH` e não na pasta atual. Um shell que procurasse primeiro na pasta atual (o `cmd.exe`) deixaria um `cortex.exe` do workspace tomar o lugar do comando já aprovado; por isso a regra não se estende a ferramentas desse tipo.
- Testado no Windows; nenhum outro sistema foi exercitado.
- Um agent com o papel Orchestrator ([ADR 0035](0035-papel-orquestrador-e-pausa-de-agent.md)) não participa: não tem shell, só as ferramentas do Cortex. Fica fora da lista de participantes, não recebe a skill nem o comando e `delegate_task` lhe é negado.

## Atualização (2026-11-08): sempre ligada

A colaboração deixou de ter interruptor por projeto. Ela fica ligada para todo projeto que usa o Cortex, e a skill é conferida e reinstalada quando falta ou foi alterada em três momentos: ao iniciar o Cortex, ao trocar de workspace (que reinicia o Core com `start_with`) e ao criar um projeto. Uma configuração que não pode terminar (MCP desligado, comando `cortex` ausente ou gravação da skill falhando) deixa o projeto desligado, com o motivo na visão de colaboração, e registra `collaboration.setup_failed` no log; a partida e a criação do projeto não falham por isso. Pedir para desligar é recusado com `collaboration.always_on`.

O que continua valendo: a seção 2 descreve o que a verificação grava (`collaboration.json` e a skill), e os limites conhecidos acima. Onde a seção 2 fala em "um interruptor" ou "a pessoa liga", leia "a verificação liga".

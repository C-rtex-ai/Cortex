# ADR 0019 — Cortex contido em um Job Object e limpeza de gravações parciais no boot

- **Status:** aceito (WP-01, rascunho para revisão)
- **Data:** 2026-10-18
- **Contexto:** o WP-01 mata o processo do Cortex de verdade (`TerminateProcess`) em pontos definidos e confere o que o próximo boot encontra (Plan §4.3, I7, I9, I10, I11). O harness é `crates/cortex-bootstrap/tests/kill_recovery.rs`. Os 20 testes nos pontos definidos passaram, mas a morte em momentos aleatórios de um laço de start/stop mostrou dois defeitos reais.

## Achados

1. **Processo suspenso, sem job e sem registro.** Todo processo nasce com `CREATE_SUSPENDED`, entra no Job Object da própria árvore (`AssignProcessToJobObject`) e só então é registrado e retomado. Se o Cortex morre dentro do `CreateProcess`, o kernel termina de criar o filho mesmo assim: o processo existe, suspenso (`Wait:Suspended`, uma thread), com o Cortex morto como pai, fora de qualquer job (o kill-on-close não o alcança) e sem registro em `processes.json` (o recovery não tem como identificá-lo). Em 16 mortes de laço, antes da correção, 4 deixaram um `cmd.exe` suspenso vivo. Os três caminhos de criação têm a mesma janela: `launch_piped`, `Console::spawn_suspended` (ConPTY) e `SystemCommands`.
2. **Arquivo temporário órfão.** `write_atomic` grava `.<arquivo>.<uuid>.tmp` e renomeia. Uma morte entre a gravação e o rename deixa o temporário para sempre (`.agents.json.<uuid>.tmp` ou `.processes.json.<uuid>.tmp` apareceu nas duas mortes do ponto `tree_killed_too` da primeira rodada e em 6 das 16 mortes de laço antes da correção). O alvo nunca foi substituído, então o estado está íntegro; sobra lixo que ninguém limpa.

## Decisões

### 1. O processo do Cortex entra em um Job Object com kill-on-close

`processes::contain_this_process()` cria um Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) e coloca nele o próprio processo, uma vez por processo do SO, em `start_with`, logo depois do lock da instância e antes de qualquer criação de processo. Todo filho nasce dentro desse job, inclusive o que o kernel termina de criar depois da morte do pai, e o OS o encerra quando o último handle fecha, que é na morte do Cortex, qualquer que seja a causa. Os jobs por árvore (um por processo de runtime, ADR 0005) continuam como são, aninhados dentro dele (Windows 8 ou superior).

Se a contenção não puder ser aplicada, o Cortex segue: registra `process.containment_unavailable` (aviso) e fica com a garantia anterior (jobs por árvore, sem cobrir a janela do `CreateProcess`). Isso respeita I12.

Consequência de produto: nenhum filho do Cortex sobrevive a ele. Hoje isso já era a regra (Plan §47.1) para runtimes e comandos, e o código de produção só cria processos por esses três caminhos; o crate do app desktop não abre programa nenhum (sem plugin de shell ou opener, sem `Command::new`). **Se um dia o Cortex precisar iniciar um programa que deve sobreviver a ele (editor, instalador, relançamento do app), isso exige `JOB_OBJECT_LIMIT_BREAKAWAY_OK` e `CREATE_BREAKAWAY_FROM_JOB` explícitos naquele ponto.**

Para reverter: remover a chamada em `start_with`.

### 2. O boot remove as gravações parciais da execução anterior

Depois de obter o lock e antes da primeira gravação, `start_with` chama `filesystem::remove_partial_writes` no diretório de dados: remove só arquivos regulares, diretamente no diretório, cujo nome é o que `temp_path_for` produz (`.<nome>.<uuid de 36 caracteres>.tmp`). O lock da instância (I13) garante que não há outro escritor. Cada arquivo removido vira `storage.partial_write_removed` (aviso). Uma falha de listagem ou remoção é registrada e nunca impede o start.

## Alternativas descartadas

- **`PROC_THREAD_ATTRIBUTE_JOB_LIST` no `CreateProcess`.** Fecha a janela por construção, mas o `std::process::Command` não expõe o atributo no Rust estável. Exigiria reimplementar a criação com pipes (linha de comando, ambiente, stdio) em código `unsafe`. Maior superfície e risco de regressão para o mesmo efeito.
- **Registro de intenção antes do `CreateProcess` e varredura no boot pelo vínculo de pai.** Correto (o filho criado depois do pai e antes da sua morte, com PID de pai igual ao da instância morta, é provadamente dele), mas precisa de um campo novo no schema persistido e de código de varredura. Fica como reserva se a contenção se mostrar insuficiente.

## Evidência

- `kill_recovery.rs`: 20 mortes nos pontos definidos (10 pontos × 2), mortes em 8 momentos de um laço de start/stop (repetido em várias rodadas), 1 sobrevivente real plantado e encerrado com a árvore, 1 PID reutilizado preservado.
- Antes da contenção, 4 de 16 mortes de laço deixaram o processo suspenso; depois, 0 de 120. O teste determinístico `a_contained_cortex_takes_a_child_still_suspended_with_it` reproduz a condição sem corrida e tem o controle `without_the_containment_a_child_still_suspended_outlives_the_kill`, que mostra o vazamento sem a contenção.
- Aplicativo real (Tauri + WebView2 + Claude Code real em terminal, sem prompt): parada normal e morte abrupta com o runtime em `READY`, sem processo restante e com o agente `CRASHED(recovery.cortex_restart)` no reinício.

## Limites

- A janela do `CreateProcess` fecha para filhos criados pelo Cortex; processos que um filho cria já herdam o job do filho e, por ele, o do Cortex.
- Não verificado: o aninhamento quando o Cortex já roda dentro de um job que proíbe aninhar (não existe no Windows 8 ou superior, mas não foi testado em um instalador real) e os runtimes Codex e OpenCode com processos reais (os testes usam um stub e o Claude Code).

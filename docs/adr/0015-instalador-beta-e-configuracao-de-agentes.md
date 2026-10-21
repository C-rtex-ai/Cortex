# ADR 0015 — Instalador 0.2.0, configuração dos CLIs de agentes na primeira execução e download do beta

- **Status:** aceito
- **Data:** 2026-10-16
- **Contexto:** o usuário pediu um instalador Windows distribuível para o beta: o testador aprovado baixa o `.exe` da landing page, instala o Cortex e pode instalar Claude Code, Codex e OpenCode. Cada CLI é opcional, e o que já existe é detectado e preservado. Cortex verifica o resultado e diz o que falta, inclusive o login, e o download respeita o controle de acesso do beta. O instalador NSIS por usuário já existia (ADR 0012). O cadastro do beta, com o bucket privado e as URLs assinadas, também existia (ADR 0007, `apps/landing/supabase`). Faltavam a configuração dos CLIs, a descoberta deles sem reiniciar, os metadados do instalador na landing e o build em CI.

## Decisões (confirmadas com o usuário)

1. **Configuração dos CLIs na primeira execução do Cortex**, não dentro do NSIS. A última página do setup já abre o Cortex. Uma página própria no NSIS exigiria copiar o template inteiro do Tauri (cerca de 1000 linhas, alternativa recusada na ADR 0012), e progresso, nova tentativa e verificação seriam difíceis de fazer e de testar em script NSIS. A tela **Runtimes** (sidebar → SYSTEM) abre sozinha na primeira execução e continua disponível depois para conferir, repetir e seguir os passos manuais.
2. **Publicação no CortexBETA:** em 2026-10-16 o agente aplicou a migração `beta_installer_metadata` e publicou a Edge Function `beta` (versão 18, `verify_jwt` desligado como antes). Os 132 testes SQL passaram no projeto, numa transação desfeita no fim. O upload do `.exe` ao bucket privado fica com o usuário, pelo dashboard, porque o agente não tem a chave de serviço. Depois do upload, o objeto é registrado por um SQL validado (`beta_publish_installer`). Em 2026-10-17 o usuário enviou o arquivo para a raiz do bucket. O conteúdo foi conferido contra o build: mesmo tamanho e mesmo ETag, o MD5 multipart do arquivo local. A versão 0.2.0 foi publicada como `Cortex_0.2.0_x64-setup.exe`, e a URL pública do objeto continua recusada (HTTP 400).
3. **Versão 0.2.0.** O build muda a descoberta e acrescenta a configuração, então não reaproveita o número nem o SHA-256 publicados da 0.1.0.
4. **Git:** commit em `feat/windows-installer-agent-setup`, sem push.

## Métodos de instalação (verificados nas fontes oficiais em 2026-10-16)

| CLI | Método | Por quê |
| --- | --- | --- |
| Claude Code | `winget install --id Anthropic.ClaudeCode --exact --source winget --scope user --no-upgrade --silent --accept-package-agreements --accept-source-agreements --disable-interactivity` | A página de setup da Anthropic lista o pacote. O winget confere o SHA-256 do manifesto, instala por usuário (portable) e não abre shell. O instalador nativo (`irm https://claude.ai/install.ps1 \| iex`) fica como passo manual. |
| Codex | o instalador standalone da OpenAI, `irm https://chatgpt.com/codex/install.ps1 \| iex`, em `powershell.exe -NoLogo -NoProfile -NonInteractive -Command`, com `CODEX_NON_INTERACTIVE=1` | É o método do README do Codex. Instala por usuário, sem Node, confere o SHA-256 do pacote e cria o layout que o adapter já conhece. O pacote winget `OpenAI.Codex` atrasa versões e traz só o exe, sem os auxiliares do sandbox. O npm exigiria Node e um caminho aninhado não verificado. |
| OpenCode | `npm install --global opencode-ai`, executado como `node.exe <npm-cli.js>` | É o método da documentação do OpenCode e o layout que o adapter já acha. O winget `SST.opencode` não é do fornecedor. O zip do GitHub exigiria download e extração próprios do Cortex. |

- **Sem shell para entrada externa.** Os argumentos são constantes dos adapters e de `cortex-infrastructure::commands`; nada digitado chega a uma linha de comando. A única invocação de PowerShell é a do fornecedor do Codex. A URL é constante e validada: só `https://` e `[A-Za-z0-9:/._-]`, nada que feche a string. Nenhuma `-ExecutionPolicy` é alterada.
- **Nenhum pré-requisito é instalado.** Sem winget ou sem Node, a linha diz o que falta e mostra o comando manual e a documentação do fornecedor. Instalar Node seria uma mudança global, e o MSI pediria UAC.
- **Sem elevação.** Tudo roda por usuário. Se o instalador de um CLI pedir elevação, o próprio Windows mostra o prompt, que o usuário pode recusar.

## Modelo

- **Domínio (`cortex_domain::setup`).** `ExecutableLocator` diz onde procurar: o `PATH` atual e as pastas do perfil. `CommandPort` roda comandos curtos e monta o comando de instalação. `RuntimeSetup` é declarado pelo adapter e reúne `InstallMethod`, o comando manual, a URL da documentação, os argumentos de versão, `SignInProbe` (argumentos e função de leitura), o comando de login, se o login é obrigatório e o executável configurado. `AgentRuntime::setup()` é opcional e vale `None` por padrão. `HealthReport` ganhou `executable`. A porta `SetupRecordRepository` guarda o registro `setup.json`.
- **Descoberta sem reiniciar.** `SystemLocator` usa o `PATH` do processo e, em seguida, o `Path` da máquina e o do usuário lidos do registro a cada busca, com `%VAR%` expandido e duplicatas removidas. Um CLI cujo instalador acrescentou a pasta ao `PATH` depois que o Cortex abriu é encontrado sem reiniciar. Depois do `PATH`, cada adapter procura nas pastas de instalação conhecidas:
  - Claude Code: `%USERPROFILE%\.local\bin`, porque o instalador nativo não altera o `PATH`, e `WinGet\Links`;
  - Codex: `%LOCALAPPDATA%\Programs\OpenAI\Codex\bin` e `WinGet\Links`;
  - OpenCode: `%APPDATA%\npm\node_modules\opencode-ai\bin` e, sem ele, `%APPDATA%\npm\node_modules\@opencode\cli\bin` (OpenCode 2).

  O Cortex nunca escreve no `PATH`.
- **Estado de cada CLI** (`SetupStatus`):
  - `ready`: achou, responde a `--version` e diz que está logado;
  - `sign_in_required`: responde, mas não está logado;
  - `limited`: OpenCode sem provedor, que só usa modelos gratuitos;
  - `installed`: responde, mas não foi possível saber o login;
  - `not_installed`;
  - `unavailable`: achou, mas não responde, ou o caminho configurado não existe;
  - `checking`.

  Achar o executável não basta para `ready`. O login é lido por exit code ou campo fixo: `claude auth status --json` (`loggedIn`), `codex login status` (0, ou 1 com `Not logged in`) e `opencode providers list` (`N credentials`). O OpenCode 2 não tem `providers`: nele é `opencode auth list --standalone --format json`, que também lista servidores MCP (id `mcp_…`) e ferramentas como busca na web, indistinguíveis de um provedor. Só uma lista sem nada além de MCP é lida (`limited`); o resto fica `installed`. Sem `--standalone`, a consulta sobe o servidor de fundo do OpenCode 2, que continua rodando depois dela. Nenhuma saída é guardada ou registrada em log.
- **Job de instalação.** Roda um por vez, em sequência, numa thread própria. Para cada CLI:
  1. Verifica de novo.
  2. Se o CLI responde, é mantido (`already_installed`): nunca reinstala, atualiza ou rebaixa.
  3. Se existe mas não responde, a tarefa falha sem substituir nada.
  4. Se `runtimes.<id>.executable` está configurado, a tarefa falha sem instalar por cima.
  5. Senão, roda o comando oficial (timeout de 20 min) e verifica de novo. Um exit code diferente de zero vira `failed` com a última linha do instalador e o passo manual, a menos que a verificação ache o CLI.

  A última linha do instalador aparece como progresso. Cancelar encerra a árvore de processos do instalador (Job Object) e pula o resto. No `DRAINING` o Core cancela o job e espera até 5 s. Ao fim do job, a saúde dos runtimes é atualizada, e o New agent passa a ver o CLI novo.
- **Checagens** rodam em threads, fora de lock, com timeout de 45 s (o primeiro start depois de um update do Claude Code levou cerca de 43 s). Um número de sequência impede que uma checagem antiga sobrescreva uma nova. Duas checagens do mesmo runtime nunca rodam ao mesmo tempo.
- **Primeira execução:** `first_run` = `setup.json` ausente e nenhum Agent. Quem atualiza da 0.1.0 já com agentes não é levado à tela.
- **Superfícies.** Comandos do host: `runtime_setup`, `check_runtime_setup`, `install_runtimes`, `cancel_runtime_install` e `finish_runtime_setup`. Os use cases são só do desktop (`run_use_case`). Nenhuma tool MCP instala software.

## Download do beta (landing)

- **Controle de acesso no servidor, como já era.** Só um testador verificado tem token. O `POST /download` devolve uma URL assinada de 120 s do objeto no bucket privado `beta-installers`. Esconder o botão não é a autorização.
- **Metadados no servidor.** A migração `20261016120000_beta_installer_metadata.sql` acrescenta `installer_version`, `installer_size`, `installer_sha256` e `installer_published_at`: os quatro vêm juntos e só com `installer_object`. `beta_access` passa a devolver `installer` (versão, nome do arquivo, tamanho, SHA-256, data). O handler repassa só esses campos e nunca bucket ou objeto.
- **Publicação.** `beta_publish_installer(program, object, version, sha256)`, só `service_role`, confere que o objeto existe em `storage.objects` e lê o tamanho de lá. `beta_unpublish_installer` desfaz. O script `apps/landing/scripts/installer-metadata.mjs` calcula o SHA-256 e imprime o caminho do objeto e o SQL. Uma versão nova é: upload, um SQL e nenhum deploy da landing.
- **Seção de download:**
  - versão, arquitetura x64, requisitos honestos (testado no Windows 11; Windows 10 1809+ esperado, não testado), tamanho e SHA-256 com cópia;
  - aviso de que o instalador não é assinado;
  - CLIs opcionais, sem assinatura nem créditos;
  - link para `/docs/installation.html`, cuja documentação não menciona o beta;
  - estado de "ainda não publicado".

## Release e CI

`.github/workflows/windows-installer.yml` roda em `windows-latest`, por tag `v*.*.*` igual à versão do `Cargo.toml` ou por disparo manual. Testa UI e Rust, roda `npm run installer`, escreve `SHA256SUMS.txt` e guarda o artefato por 30 dias. Não usa segredo, não assina e não publica. O beta é privado e o GitHub Releases de um repositório privado não serve aos testadores. A assinatura está documentada em `docs/release.md` (certificado OV/EV ou serviço de nuvem, `certificateThumbprint`/`signCommand`). Não há certificado, e o build é declarado não assinado.

## Revisão independente (2026-10-16)

Um revisor somente leitura reportou 8 achados, todos confirmados e corrigidos:

1. **Instalação via npm detectada (alta).** Claude Code ou Codex instalados por npm, com só `claude.cmd`/`codex.cmd` no `PATH`, apareciam como "não instalados" e seriam instalados uma segunda vez. Agora são `runtime.unsupported_install`: indisponível e nunca instalável.
2. **`PATH` atual no npm.** A instalação npm recebe o `PATH` atual, com a pasta do `node.exe` à frente, porque os scripts do pacote chamam `node`. O instalador do fornecedor também recebe o `PATH` atual.
3. **Checagens sem sobreposição.** "Check again" não sobrepõe uma checagem em andamento, e as checagens do job contam como em andamento.
4. **Cancelar durante uma checagem.** Encerra a tarefa como cancelada e não registra o runtime como "não responde".
5. **Leitura limitada da saída.** A saída é lida em blocos, com `\r` e `\n` encerrando a linha na hora e cada linha limitada a 8 KiB.
6. **`--no-upgrade` no winget,** conferido em `winget install --help`.
7. **Caminho configurado que não existe.** Aparece como indisponível, com "Fix or remove", sem oferta de instalação.
8. **`setup.json` ilegível.** Não desativa a tela: a primeira execução deixa de ser oferecida, e `finish` regrava o arquivo.

## Validação

Ver o "Registro" em `Planning/TODO.md` e a resposta final da sessão: testes de domínio, adapters, infraestrutura, aplicação, host, UI, landing, Edge Function e SQL, o build do instalador com o SHA-256 em `docs/releases.md`, e o que ficou sem verificar.

## Limitações

- Sem certificado: SmartScreen avisa, e o usuário precisa conferir o SHA-256.
- O OpenCode precisa de Node.js. Sem ele, a instalação é manual.
- O OpenCode 2 (`@opencode/cli`) sucede o OpenCode 1 e toma o mesmo comando `opencode`. Ele apareceu na máquina do usuário durante a sessão, instalado fora dela às 13:13, e primeiro foi recusado com `runtime.unsupported_version`. Agora é suportado, conferido contra o 2.0.31, mas só no layout do npm (`node_modules\@opencode\cli\bin`). O Cortex continua instalando apenas o OpenCode 1 (`opencode-ai`), e só quando não acha nenhum dos dois.
  - **Igual ao OpenCode 1:** `initialize` (ACP 1, `agentInfo.version`), `session/new`, `session/set_config_option` (modelo desconhecido → `-32602`), `session/prompt`, `session/cancel` (`stopReason: cancelled` em milissegundos) e a saída com código 0 ao fechar o stdin.
  - **Diferente:**
    - `opencode acp` recusa `--cwd` e sai com código 1. O processo já roda na raiz do Project, e o `session/new` informa o `cwd`.
    - `OPENCODE_PERMISSION` é ignorado: na conferência, um turno criou um arquivo sem pedir permissão. As mesmas regras vão em `OPENCODE_CONFIG_CONTENT`, na chave `permission`, e o OpenCode 2 as converte em regras `ask` de edit, shell e webfetch, que ficam depois das regras padrão do agente Build (`opencode debug agents`). Um `OPENCODE_CONFIG_CONTENT` que não é objeto JSON não carrega as regras, e então o adapter não inicia o processo.
    - `providers list` não existe. O login é lido como descrito acima.
    - Comandos como `auth list` e `debug config` usam um servidor de fundo compartilhado (`opencode service`), que sobe sozinho, continua rodando depois do comando e fica com o ambiente do comando que o subiu, não com o de quem o chama depois. O `acp` não usa esse servidor.
  - **Gate de versão:** o adapter prepara o lançamento pelo local do executável. O layout npm do OpenCode 2 é lançado como OpenCode 2; qualquer outro, como OpenCode 1. Um handshake que informa a outra versão principal é recusado, porque as regras de permissão não teriam sido lidas. Um OpenCode 2 fora do layout npm cai no `--cwd` e falha ao iniciar.
  - **Permissão conferida no OpenCode 2 (2026-10-17):** um turno com `opencode/big-pickle`, numa pasta descartável e vazia, recebeu só `OPENCODE_CONFIG_CONTENT={"permission":{"edit":"ask","bash":"ask","webfetch":"ask"}}`, como o adapter manda, e o pedido de criar `probe.txt`.
    - O OpenCode 2 pediu `session/request_permission` (`kind: edit`, ferramenta `write`) antes de escrever.
    - A opção de recusa (`optionId: reject`), escolhida pela mesma regra do adapter, foi aceita, e a chamada da ferramenta terminou `failed`.
    - A pasta ficou vazia, e a resposta chegou em `agent_message_chunk`.
    - Depois da recusa, o próprio OpenCode 2 encerrou o turno com `stopReason: cancelled`, sem interrupção do Cortex. O adapter informa isso como `interrupted`, com a mensagem "OpenCode cancelled the turn itself": uma recusa precisa do usuário, como uma interrupção, e não de nova tentativa. A orquestração trata `interrupted` como `UserActionRequired`.
- O Claude Code instalado pelo winget não se atualiza sozinho (`winget upgrade Anthropic.ClaudeCode`).
- O instalador do Codex é um script do fornecedor baixado na hora: a autenticidade vem do TLS de `chatgpt.com`/`releases.openai.com` e do SHA-256 que o próprio script confere. O Cortex não verifica uma assinatura do script.
- Agentes iniciados enxergam o `PATH` do processo do Cortex, não o atualizado. Só a busca do executável usa o `PATH` atual.
- Os testes não executam instaladores reais: o job usa `FakeCommands`, e o executor real é testado com `cmd.exe`. A instalação real nos três CLIs fica para o teste manual numa máquina limpa (`docs/release.md`).

# ADR 0001 — Fundação técnica do Cortex

- **Status:** aceito (Sessão 1)
- **Data:** 2026-10-03
- **Contexto:** o Plan §0.4 deixa linguagem, framework desktop, persistência e bibliotecas para a sessão que precisar escolhê-los; a Sessão 1 fixa essas escolhas. Requisitos que guiaram a decisão: Windows primeiro, controle de árvores de processos com kill-on-close (§47.1), defaults conservadores de recursos (§3.4, §47.12), escrita atômica com `schema_version` (§30), camadas com regra de dependência verificável (§6.5) e UI em React (TODO, layout de referência).

## Decisões

### 1. Tauri 2 + Rust no Core; React na UI

- **Motivo:** o Core (domínio, aplicação, infraestrutura) é escrito em Rust e a UI é React no WebView2 via Tauri 2.
- **Benefício:** acesso nativo a Job Objects (criar o processo suspenso, associá-lo ao job e retomá-lo, sem corrida) e a ConPTY para as Sessões 4–5. Lock de arquivo do próprio `std`. Consumo de memória bem menor que o do Electron. Máquinas de estado como `enum` com `match` exaustivo.
- **Trade-off:** duas linguagens; compilação mais lenta; os tipos de IPC Rust↔TypeScript precisam ser mantidos em sincronia (decidir na S2 se serão gerados ou escritos à mão).
- **Impacto:** CLI (S13) e MCP (S6) reutilizam os crates do Core. A UI só fala com o Core por comandos/eventos do Tauri que chamam a Cortex API.

### 2. Uma camada por crate, com teste de arquitetura

| Crate | Camada | Pode depender de |
| --- | --- | --- |
| `cortex-domain` | Domain: erros, `InvalidStateTransition`, portas, IDs, `CorePhase` | — |
| `cortex-application` | Application: `CortexApi` | domain |
| `cortex-infrastructure` | Infrastructure: dirs, lock, filesystem, storage, config, logger, clock, ids | domain |
| `cortex-bootstrap` | Composition root único (`start` → `RunningCore::shutdown`) | domain, application, infrastructure |
| `cortex-desktop` (`apps/desktop/src-tauri`) | Presentation (host Tauri) | application, bootstrap |

O compilador só permite importar dependências declaradas. O teste `crates/cortex-bootstrap/tests/architecture.rs` lê `cargo metadata` e falha se uma aresta proibida aparecer, se um crate novo não declarar sua camada ou se `tauri` aparecer fora da Presentation. Consequência: a UI não acessa persistência nem infraestrutura.

### 3. Persistência: um arquivo JSON por registro, escrita atômica

- `StoragePort` (domínio) com `read_record`/`write_record` sobre objetos JSON. O `FileStorage` grava `<data_dir>/<key>.json` e injeta `schema_version` em todo registro.
- Na leitura, se `schema_version` for diferente do esperado ou estiver ausente, o erro é `storage.unsupported_schema_version`. JSON inválido gera `storage.corrupt_record`. Um BOM UTF-8 inicial é aceito, porque editores do Windows e o PowerShell 5.1 o gravam (§47.6). Migrações não existem ainda: só a versão 1.
- Escrita atômica (`FilesystemPort::write_file_atomic`): o conteúdo vai para um arquivo temporário `.<arquivo>.<uuid>.tmp` no mesmo diretório, recebe `sync_all` e só então o temporário é renomeado sobre o destino (`MoveFileExW` com substituição). Como o nome é único entre processos, não colide com um órfão de outro processo que tenha o mesmo PID. Se o rename for negado por bloqueio transitório (antivírus, indexador; §47.10), há retry limitado com backoff de 10/20/40/80 ms. Em qualquer falha o temporário é removido e o destino fica intacto.
- **Trade-off:** não há transação entre vários registros. Quando a S17 exigir snapshot + journal, avaliar SQLite atrás da mesma porta.

### 4. Configuração

`<data_dir>/config.json`, carregado e validado no startup. Se não existir, é criado com os defaults abaixo para o operador ter o que editar. Campos ausentes assumem o default. Campos desconhecidos são rejeitados, para que erros de digitação não passem em silêncio. Qualquer erro vira `config.invalid` (categoria `user`), com o caminho do campo, o motivo e a correção.

| Campo | Default | Faixa |
| --- | --- | --- |
| `logging.level` | `info` | `error`, `warn`, `info`, `debug`, `trace` |
| `logging.max_file_bytes` | `5242880` (5 MiB) | 64 KiB – 1 GiB |
| `logging.max_files` | `3` (inclui o arquivo ativo) | 1 – 20 |

### 5. Diretórios e instância única

- Diretório de dados, em ordem de precedência: `BootOptions.data_dir`, a variável `CORTEX_DATA_DIR` (precisa ser caminho absoluto) e `%LOCALAPPDATA%\Cortex`. Os logs ficam em `<data_dir>\logs`.
- Instância única (I-L3): `std::fs::File::try_lock` em `<data_dir>\cortex.lock`. Uma segunda instância recebe `instance.already_running`. O lock é do SO: some com o processo, inclusive em crash, então não existe lock "velho". No shutdown, o lock é liberado explicitamente. O arquivo é aberto sem `FILE_SHARE_DELETE`, então não pode ser apagado ou renomeado enquanto está travado; isso impede que uma segunda instância crie um arquivo novo e o trave.

### 6. Logging estruturado

O `FileLogger` (`LogPort`) grava uma linha JSON por registro em `logs\cortex.log`, com os campos `ts` (RFC 3339 UTC, vindo do `ClockPort`), `level`, `module`, `event`, `correlation_id` e `fields`.

- **Redaction na borda:** um valor do tipo `Secret` vira `LogValue::Redacted` quando o registro é montado, então o conteúdo nunca chega ao sink.
- **Limite:** o arquivo rotaciona ao atingir `max_file_bytes` e no máximo `max_files` arquivos são mantidos. Os renames da rotação usam o mesmo retry com backoff da escrita atômica. Se a rotação ainda assim falhar (por exemplo, um visualizador segura o arquivo sem `FILE_SHARE_DELETE`), o arquivo ativo é truncado e o primeiro registro escrito é `logger.rotation_failed`. O log é aberto com acesso de escrita, não `append`: no Windows, um handle só de append não consegue truncar. Se o próprio log não puder ser escrito, um aviso único vai para o stderr.
- **Por que não `tracing`:** evitar um subscriber global e manter o contrato de redaction e de `correlation_id` obrigatório explícito na porta.

### 7. Erros, IDs, tempo e lifecycle

- `CortexError {code, category (user|integration|internal), message, cause?, remediation?, correlation_id}`. A causa é preservada e exposta por `Error::source`. `InvalidStateTransition {machine, from, to}` é o erro base das máquinas de estado.
- IDs: UUID v7 (`IdPort`). Tempo: `ClockPort` (ms desde a época Unix). Ambos são injetados, e nos testes são substituídos por fakes.
- Ciclo do Core: `CorePhase` `STARTING → READY → DRAINING → STOPPED`, validado no domínio e conduzido pela `CortexApi`. Cada transição gera um log (`core.ready`, `core.draining`, `core.stopped`). `RunningCore::shutdown` é idempotente, inclusive sob chamadas concorrentes.

### Dependências adicionadas

| Crate | Onde | Por quê |
| --- | --- | --- |
| `tauri`, `tauri-build` | Presentation | Host desktop + WebView2 |
| `serde`, `serde_json` | domain, infrastructure | Registros e config em JSON; log em JSON |
| `serde_path_to_error` | infrastructure | Caminho exato do campo inválido na config |
| `uuid` (v7) | infrastructure | IDs únicos ordenáveis por tempo (RFC 9562) |
| `tempfile` (dev) | testes | Diretórios temporários com limpeza garantida |

## Limitações conhecidas

- Erros de startup aparecem no stderr. Builds de release não têm console, então esses erros ficam invisíveis até a S2 (2.2) exibi-los na UI.
- A janela mostra apenas uma página estática (`apps/desktop/ui/index.html`), que a S2 substitui pelo React.
- Logoff ou desligamento do SO (§47.13): o host chama `shutdown` no `RunEvent::Exit`. Pelo código do tao, esse é o último evento após `WM_ENDSESSION`. O caminho não foi exercitado com um logoff real. A S5 precisa garantir que o drain de processos caiba no tempo que o SO concede. Suspensão/hibernação ficam com o Supervisor (V2).
- Falha ao criar a janela: quando o Tauri entra em panic no setup, o host captura o panic e o Core passa por drain e stop (validado com uma falha injetada no setup). Já um runtime WebView2 inválido (`WEBVIEW2_BROWSER_EXECUTABLE_FOLDER` apontando para uma pasta inexistente) não gera panic: o Tauri segue rodando sem janela. Esse diagnóstico fica para a UI de startup (S2) e o `doctor` (S17).
  - **Atualização de 2026-10-18 (WP-02, QA F-02):** esse estado deixava o Cortex vivo para sempre, sem drain, com a porta MCP e o lock da instância presos e sem janela que o fechasse: o `tauri-runtime-wry` só registra a falha com `log::error!` e o Cortex não instala logger. Agora o hook `setup` pergunta ao runtime se a janela existe (`window_is_open`); se não, registra `window.unavailable` e sai pelo caminho normal (`exit(1)`, `RunEvent::Exit`, drain). Um WebView2 que nunca termina de subir prende a thread do laço dentro do `Ready` (o tao enfileira WM_CLOSE e o pedido de saída até o handler voltar): um guarda de 60 s (`guard_window_opening`, armado só quando o runtime do WebView2 está instalado, para não matar o diálogo do próprio Tauri) faz o drain por outra thread e encerra o processo com código 1. Teste com o binário real: `apps/desktop/src-tauri/tests/window_failure.rs`. Continua sem mensagem na tela: o rastro é o log e o stderr.
  - **Atualização de 2026-10-22 (fechamento intermitente, `Planning/wp06-run.md`):** o app só sai quando o runtime recebe o `Destroyed` da última janela e o transforma em `ExitRequested` e `Exit`. Uma vez ele ficou vivo, sem janela e sem drain, depois de um pedido de fechamento; não se reproduziu depois. O host agora registra `window.close_requested`, `window.destroyed` e `window.exit_requested`, e arma um guarda de 10 s (`guard_window_closing`) no primeiro pedido de fechamento da janela principal: se o `Exit` não vier, registra `window.close_stalled`, faz o drain do Core e sai com código 1.
- Um temporário `.<arquivo>.<uuid>.tmp` deixado por crash no meio de uma escrita é ignorado na leitura, mas não é removido automaticamente.
- Os dados do WebView2 ficam no diretório padrão do Tauri (`%LOCALAPPDATA%\dev.cortex.desktop`), fora de `<data_dir>`.

## Como executar

```bash
cargo run -p cortex-desktop
```

Desde a S2 o host embute o frontend: rode antes `npm ci && npm run build` em `apps/desktop/ui` (ADR 0004).

```bash
cargo test -p cortex-domain -p cortex-application -p cortex-infrastructure -p cortex-bootstrap
```

# ADR 0039 — Inteligência de projeto: olhar somente-leitura e limitado, instruções revisadas pelo usuário e entrega por referência

- **Status:** aceito (Sessão 04 do sprint de inicialização, WIT-33)
- **Data:** 2026-11-12
- **Contexto:** a pessoa conecta uma pasta como Project e precisa entender o que há nela (repositório, stack, arquivos de instrução) e decidir o que dessas instruções chega aos Agents. Instruções de um repositório são texto não confiável: informam, nunca mandam. Ficam de fora: integração GitHub remota, clone, commit, PR, indexação semântica, execução de scripts do projeto, e qualquer mudança em orquestração, roteamento KEV-4B ou adaptadores de CLI.

## Diagnóstico (o que já existia)

- `Project` é `{project_id, name, root_path, created_at}` em `projects.json`. `create_project` exigia raiz absoluta, Unicode e diretório existente. Não havia remoção de Project, Context Manager, indexador nem leitor de `CLAUDE.md`/`AGENTS.md`. O "workspace" do ADR 0017 é o diretório de dados do Core, outra coisa.
- O contexto entra num Agent por três vias: as referências de skills de `RuntimeStartRequest.skills` (ADR 0014; os três adapters as entregam: índice no system prompt do Claude Code, developer instructions do Codex, `instructions` do OpenCode), o contexto de handoff de um Task (ADR 0026) e o MCP. A preparação da sessão é `start_session` (`cortex-application/src/runtime.rs`). Permissões e aprovações (`PermissionCheck` por `Action`, ADR 0008/0035) não passam por nenhum texto de projeto.
- Git só rodava em `worktrees.rs` (ADR 0027), pelo `CommandPort`. A fronteira segura de arquivos já existia em `artifacts.rs` e `skills.rs`: links não seguidos, raiz canônica, limites de bytes, SHA-256.
- Já havia o seletor nativo de pasta (`tauri-plugin-dialog`, capability `dialog:allow-open`) e o `Redactor` (formas conhecidas de token).

## Decisões

1. **Um olhar, não um índice.** `ProjectScannerPort` (`access`, `scan`, `instructions`) lê a pasta a cada chamada, dentro de limites fixos. Nada é indexado em segundo plano; "atualizar" é pedir de novo (`Look again`) ou iniciar uma sessão, que reverifica só os arquivos de instrução. O adapter é `FsProjectScanner` (`cortex-infrastructure/src/project_scan.rs`).
2. **Git pelo runner existente.** `worktrees::Git` virou `pub(crate)` e ganhou `run_lines`. `rev-parse --show-toplevel --git-dir --git-common-dir` diz onde está o repositório (subpasta, worktree ligado) e `status --porcelain=v2 --branch --untracked-files=normal --ignore-submodules=all` diz branch, `HEAD` e o que difere, contado linha a linha à medida que chega (a saída que o `CommandPort` guarda é só o fim). Argumentos fixos, sem shell, hooks e `core.fsmonitor` desligados, `GIT_OPTIONAL_LOCKS=0` (nada é escrito, nem o índice), `GIT_TERMINAL_PROMPT=0`, locale `C`, prazos de 10 s e 20 s. Estados: sem Git instalado, fora de repositório, `.git` quebrado ou ilegível (propriedade duvidosa, índice corrompido), sem commit, `HEAD` solto, subpasta, worktree ligado. Antes do `status`, `git config --name-only --get-regexp ^filter.` lista os filtros de arquivo (`filter.<nome>.clean` etc.) que a configuração define e cada um é desligado só para essa chamada (`-c filter.<nome>.clean=`, `.smudge=`, `.process=`, `.required=false`): sem isso o `status` roda o comando do filtro de um repositório que chegou com a própria configuração (verificado em teste com um filtro real). Mais de 64 filtros, ou um nome que o `-c` não carrega, e o `status` não roda (`unreadable`). Um `status` que estoura o prazo mantém o cabeçalho e marca as contagens como parciais.
3. **Stack só por manifestos e marcadores.** `package.json`, `Cargo.toml`, `pyproject.toml`, `requirements.txt`, `go.mod`, `pom.xml`, `build.gradle(.kts)`, `composer.json`, `Gemfile`, `pubspec.yaml` são lidos (até 256 KiB cada); `tsconfig.json`, travas de pacote, `Dockerfile`, configurações de framework etc. só pela existência. Cada achado traz evidência (caminho relativo e a dependência) e confiança: **alta** (arquivo presente ou dependência declarada em manifesto que fez parse), **média** (texto de manifesto que não fez parse, ou que não foi lido), **baixa** (nome casado de forma solta em arquivo pouco estruturado). Sem manifesto, nada é afirmado; nunca se infere por extensão de arquivo.
4. **Instruções são dados, e o usuário decide.** Fontes: `AGENTS.md`, `AGENTS.override.md`, `CLAUDE.md`, `.claude/CLAUDE.md`, `CLAUDE.local.md`, na raiz e em até 3 níveis de subpastas. Cada arquivo nasce `pending` (nada é entregue). O usuário inclui (aprovando o SHA-256 que viu) ou exclui; um arquivo incluído cujo conteúdo muda vira `changed` e não é entregue até ser incluído de novo (a decisão é sobre conteúdo, como a das skills). Excluir vale mesmo que o arquivo mude. O texto nunca é lido por diretivas. **O usuário só aprova o que vê por inteiro**: a prévia escreve todo caractere oculto, de controle ou de direção como `<U+XXXX>` e mascara valores com forma de segredo; um arquivo cuja prévia teve de mascarar algo (`looks_secret`) ou que tem caracteres que enganam um leitor (controles, direção, "tag" Unicode, seletores de variação fora dos de emoji: `hidden_characters`) fica `unavailable` e não pode ser incluído até ser corrigido (zero-width joiners e seletores de emoji aparecem escritos, mas não bloqueiam).
5. **Entrega pelo canal que já existe.** O arquivo incluído e inalterado vira um `SkillRef` anexado às skills em `start_session` (só para runtime que declara `skills`; Orchestrator não recebe, como com skills). Ordem: projeto inteiro primeiro, depois pasta por pasta, e na pasta pela ordem de `INSTRUCTION_FILES`. Os limites são os das skills: no máximo 32 referências e 12 000 caracteres de índice no total, e no máximo 8 arquivos de instrução por Agent; o que não cabe fica de fora, nunca é cortado. O Agent recebe o caminho de uma **cópia** dos bytes aprovados, mantida pelo Cortex em `<data dir>/project-context/<project_id>/<sha256>.md`, nunca o do arquivo do projeto: o que ele lê é o que o usuário aprovou mesmo que o arquivo mude depois (`git pull`, edição), nenhum nome do projeto vira caminho que um CLI possa ler como padrão (o `instructions` do OpenCode aceita globs) e o `--add-dir` do Claude Code abre só a pasta das cópias. A cópia é conferida a cada início de sessão e reescrita se alguém a alterou; sem cópia, o arquivo não é entregue. A referência tem só texto escrito pelo Cortex e o caminho relativo (sem controle, ocultos nem `* ? [ ] { } < > | " ' ` `): nada do texto do arquivo entra nas instruções do Agent, e o índice já diz que a skill é orientação que não concede nem muda permissão. O arquivo do projeto é relido a cada início de sessão e a impressão digital é conferida de novo. **Excluir não impede o CLI de ler o próprio `CLAUDE.md`/`AGENTS.md`**: os CLIs carregam esses arquivos sozinhos a partir da pasta em que rodam e Cortex não pode desligar isso sem mexer nos adaptadores (fora do escopo); excluir só impede que o Cortex os entregue.
6. **Só o desktop olha e decide.** `inspect_project`, `set_project_instruction` e `remove_project` rodam por `run_use_case` sem `Action`: não há ferramenta MCP, nem Agent, que leia o resultado ou mude o que um Agent recebe (como `set_skill_enabled`).
7. **Persistência por Project.** Registro `project_context` (`project_context.json` no diretório de dados do workspace, `schema_version` 1): uma entrada por Project com `{path, included, fingerprint, decided_at}`. Nenhum texto de arquivo é gravado. Trocar de workspace (ADR 0017) troca o registro junto com o resto.
8. **Remoção segura.** `remove_project` recusa (`project.in_use`) enquanto houver Agents no Project, apaga o Project e o contexto dele e não toca na pasta em disco nem no histórico de Objectives. Trocar de projeto é escolher outro Project conectado (ou conectar outra pasta).
9. **Pasta ilegível é recusada na seleção.** `create_project` passou a chamar `access` e recusa com `project.unreadable_root` uma pasta que Cortex não pode listar.

## Limites e regras de leitura

| Limite | Valor |
| --- | --- |
| Níveis de subpastas | 3 |
| Pastas listadas por olhar | 400 |
| Entradas lidas por pasta | 2 000 |
| Arquivos de instrução por olhar | 24 |
| Bytes por arquivo de instrução | 32 KiB (maior: listado, nunca lido) |
| Bytes de todos os arquivos de instrução | 256 KiB (acima: `over_budget`) |
| Manifestos lidos / bytes cada | 48 / 256 KiB |
| Arquivos de instrução entregues a um Agent | 8 (e os limites de skills) |

Pastas nunca percorridas (sem diferenciar maiúsculas): `.git`, `.hg`, `.svn`, dependências e builds (`node_modules`, `vendor`, `target`, `dist`, `build`, `out`, `bin`, `obj`, `.next`, `.gradle`, `.venv`, `venv`, `__pycache__` e afins), estado de editor e ferramenta (`.idea`, `.vscode`, `.cortex`, `.claude`), e onde vivem credenciais (`.ssh`, `.aws`, `.gnupg`, `.kube`, `.azure`, `secrets`). Uma subpasta com `.git` próprio (repositório aninhado, submódulo, worktree) é reportada e não entrada.

## Salvaguardas de filesystem

- Só nomes conhecidos são abertos (arquivos de instrução, manifestos, marcadores): nunca `.env`, chaves ou credenciais, e nenhum arquivo é aberto por causa do conteúdo.
- Links simbólicos e junções do Windows nunca são seguidos, nem dentro do projeto: um arquivo de instrução que é link vira `link` (indisponível, sem texto), todo link é reportado só pelo nome, sem consultar o destino (consultar um link para um compartilhamento de rede faria o sistema conectar-se a ele). Antes de ler, o caminho canônico tem de estar sob a raiz canônica.
- Caminhos com caracteres de controle, ocultos, de direção, de padrão (`* ? [ ] { }`) ou de marcação (aspas, crase, `< > |`, ``) são recusados (`unsafe_path`): passariam por outra linha, esconderiam texto ou valeriam por vários arquivos no índice do Agent. A fila de pastas para de crescer no limite de 400, então uma pasta com milhares de subpastas não custa mais que o limite.
- Leitura com teto de bytes (um byte além do limite, para recusar o arquivo que cresceu), UTF-8 obrigatório (BOM ignorado).
- Prévia para revisão: valores com forma de segredo mascarados (`Redactor`; uma chave privada apaga a prévia inteira) e caracteres ocultos, de controle ou de direção escritos como `<U+XXXX>`, ambos sinalizados; esses dois casos (`looks_secret`, `hidden_characters`) impedem a inclusão. O texto bruto fica só em memória (`InstructionFile::content`, fora de `Debug`), até virar a cópia aprovada. A impressão digital é do arquivo como está.
- Nenhum script do projeto roda, nenhuma dependência é instalada e não há rede.

## Dados de projeto expostos aos agentes

Só as referências dos arquivos de instrução que o usuário incluiu e que seguem iguais ao que ele viu: nome `project-instructions:<caminho relativo>`, versão (12 primeiros caracteres da impressão digital), uma descrição escrita pelo Cortex e o caminho absoluto da cópia aprovada. Nada de stack, Git, prévia ou do texto dos arquivos é injetado nas instruções. O Agent lê a cópia (em OpenCode o adapter coloca o arquivo nas `instructions`), como lê uma skill.

## Contrato IPC (acréscimo ao ADR 0004)

| Comando | Argumentos | Retorno |
| --- | --- | --- |
| `inspect_project` | `projectId` | `ProjectInsightsDto`: acesso, repositório, stack com evidência e confiança, arquivos de instrução com estado, o que não foi olhado, impedimento de worktree, runtimes que recebem instruções, Agents do Project e limites |
| `set_project_instruction` | `projectId`, `path`, `fingerprint?` | `()`; com `fingerprint` inclui (aprova esse conteúdo), sem ele exclui |
| `remove_project` | `projectId` | `()` |

Erros: `project.not_found`, `project.in_use`, `project.unreadable_root`, `instruction.not_found`, `instruction.unavailable`, `instruction.changed_since_listed`.

## Interface

Tela **Projects** entre as seções de configuração (a barra principal continua com as cinco seções do núcleo): seletor de Project, `Connect folder…` (seletor nativo e nome), `Look again`, `Remove project`, e para o Project escolhido o repositório, a stack, os arquivos de instrução (estado, prévia, Include/Exclude) e o que não foi olhado.

## Limitações e atalhos assumidos

- Entre a checagem e a leitura um arquivo do projeto pode ser trocado (`shortcut` no módulo): a cópia entregue é feita dos bytes lidos e a impressão digital é a desses bytes, então a troca aparece como `changed` e o Agent nunca lê bytes que o usuário não viu. A atualização é com abertura por handle quando a pasta não for do próprio usuário.
- As cópias de versões antigas ficam até o projeto ser removido (no máximo 24 arquivos de 32 KiB por versão aprovada).
- `git status` ainda lê a configuração do repositório e `rev-parse` procura repositórios nas pastas acima da do projeto; filtros são desligados, mas qualquer outro comando que a configuração de um repositório hostil consiga disparar fora de filtros, hooks e `core.fsmonitor` não é coberto.
- A remoção confere os Agents antes e depois de apagar o Project e desfaz se um apareceu no meio; um Agent criado entre a última conferência e o retorno ainda pode ficar sem Project (janela mínima; `start_agent` recusa com `project.not_found`).
- Instruções de usuário (`~/.claude/CLAUDE.md` etc.) estão fora da raiz autorizada e não são lidas.
- Trocar a raiz de um Project existente não foi feito: conecta-se a outra pasta e remove-se o Project antigo.
- A recusa de `remove_project` olha só os Agents; Objectives ficam como histórico e continuam apontando para o id removido.
- No Windows um link simbólico de arquivo exige privilégio: os testes de link de arquivo se dispensam sem ele, e os de pasta usam junção.

## Handoff à sessão 05

`inspect_project` é a fonte de stack, repositório e estado das instruções para a primeira tarefa guiada: `isolation_blocker` diz se um Task pode pedir `workspace_isolation` (ADR 0027), `runtimes[].takes_instructions` diz quais Agents recebem as instruções incluídas, e `agents` mostra se o Project já tem Agents. Um Agent novo recebe as instruções já incluídas na próxima partida da sessão, sem passo extra. Stack e Git não vão nas instruções do Agent; se a sessão 05 quiser isso no primeiro prompt, o dado está em `ProjectInsights`.

## Validação

- `cargo test -p cortex-domain`: manifestos (formas, malformados, sem manifesto, evidência limitada), exclusões, caminhos simples, prévia (segredo, chave privada, ocultos, BOM, não UTF-8), estados e a entrega (ordem, limites, referência sem texto do arquivo).
- `cargo test -p cortex-infrastructure`: varredura em pasta real (limites de profundidade, pastas, entradas, arquivos e bytes; pastas excluídas; repositório aninhado; links e junções; `.env` nunca aberto; caminho com controle), Git real (sem repositório, limpo, sujo sem alterar o índice, conflito, subpasta, worktree ligado, sem commit, `HEAD` solto, `.git` quebrado) e Git simulado (comandos só de leitura, respostas malformadas, prazo estourado, Git ausente), o registro por Project e a remoção.
- `cargo test -p cortex-application`: casos de uso, isolamento entre Projects, estado `changed`, entrega só de incluído e inalterado, runtime sem skills, instrução hostil, remoção com Agents.
- `cargo test -p cortex-bootstrap --test project_context`: Core real com pastas reais, Git real, reinício, link, pasta que sumiu e remoção.
- `cargo test -p cortex-desktop` e Vitest (`projects.test.tsx`): comandos e tela.

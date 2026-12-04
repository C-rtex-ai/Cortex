# ADR 0041 — Integração com repositórios do GitHub: autorização à parte, só leitura

- **Status:** aceito; implementado (WIT-35).
- **Data:** 2026-11-14
- **Contexto:** a sessão 06 do plano de inicialização pede uma conexão **opcional** do Cortex a repositórios do GitHub: escolher repositório e branch, e inspecionar o estado local (alterações, commits recentes, diff). "Entrar com o GitHub" (ADR 0038) só diz quem é a pessoa; ler repositórios é outra autorização, pedida só quando a pessoa ativa uma capacidade do GitHub, e reversível.
  - Fora deste ADR: clone, fetch, commit, push, Pull Request, comentários, CI, webhooks, GitHub Enterprise, envio de diff a agents.

## Diagnóstico (o que já existia)

- **Login (ADR 0038, WIT-32):** Supabase Auth com GitHub e Google. O escopo do GitHub é `user:email`; o `provider_token` que o GoTrue devolve é **descartado**; `AccountDto.githubRepositories` era fixo em `not_connected`. Login básico não dá acesso a repositórios, e nada guardava um token do GitHub.
- **Git local (ADR 0039, 0027):** o runner `worktrees::Git` (argumentos fixos, sem shell, hooks e `core.fsmonitor` desligados, sem lock opcional) e `project_scan::neutralized_filters` (filtros de arquivo do repositório desligados). Só devolviam **contagens** (`WorkingTree`): nenhuma lista de arquivos, histórico ou diff.
- **Infra reaproveitada:** `BrowserPort`/`SystemBrowser` (só `https://`, sem shell), o agente HTTP de `supabase_auth` (sem redirecionamento, com limite de tempo), o padrão de cofre selado com DPAPI de `identity_store`, o `Redactor` do domínio (formas de token), `FileStorage`/`Collection` para registros.
- **Sessão 05 (ADR 0040):** a revisão termina em "Check the folder"; `integrate_task` não está no desktop. Nada foi mudado ali.

## Decisões

### 1. GitHub App com device flow; nenhum segredo no app; uma permissão

O Cortex usa um **GitHub App** (não um OAuth App) e o **device flow**. O executável leva só o `client_id` público do App; o device flow e a renovação de um token obtido por ele **não pedem `client_secret`** (conferido na documentação do GitHub em 2026-11-14). O Cortex **não pede escopo OAuth** (`DEVICE_FLOW_SCOPES` é vazio): o alcance de um GitHub App é o que a sua instalação permite, e a pessoa **escolhe os repositórios ao instalar o App**.

A única permissão do App é **Metadata: read-only**, que o GitHub exige de todo App. `Capability::{ListRepositories, ListBranches}` só precisam disso, `Capability::writes()` é sempre falso, e `missing_permissions` confere o `permissions` de cada instalação antes de listar.

Descartados:
- **OAuth App.** Repositório privado exigiria o escopo `repo`, que dá **leitura e escrita** em todos os repositórios da pessoa. Não é o mínimo.
- **Reaproveitar o `provider_token` do login.** Tem `user:email` (não lê repositórios), é descartado de propósito e misturaria identidade com acesso.
- **Token colado pela pessoa (PAT).** O token passaria por campo de texto e pelo WebView.

### 2. Autorização e login são coisas diferentes

| | Login com GitHub (ADR 0038) | Integração de repositórios (este ADR) |
| --- | --- | --- |
| O que prova | quem é a pessoa | autorização de leitura de repositórios que ela escolheu |
| Quando é pedido | ao entrar | só quando a pessoa ativa uma capacidade do GitHub, depois de um consentimento na tela |
| Provedor | Supabase Auth (GoTrue) | GitHub App, direto (`github.com`, `api.github.com`) |
| Escopo / permissão | `user:email` | `metadata: read` (permissão do App, sem escopo OAuth) |
| Token | sessão do Supabase; `provider_token` descartado | token de usuário do App (`ghu_`, 8 h) e refresh (`ghr_`, 6 meses) |
| Arquivo | `identity_session.json` | `github_integration.json` |
| Serviço | `IdentityService` | `GitHubService`, sem dependência do anterior |
| Sair / desconectar | revoga no Supabase, limpa a sessão | limpa o arquivo; não mexe na conta |

Sair da conta não desconecta o GitHub e desconectar o GitHub não faz sair da conta (testado nos dois níveis: arquivos e serviços). A visão da conta perdeu `github_repositories_connected`, e `AccountDto` perdeu `githubRepositories`: o estado do GitHub vem de `GitHubDto`.

### 3. Fluxo de conexão

1. A tela mostra o **consentimento** (a permissão exata, "nada é escrito, nenhum código é lido do GitHub, nada é clonado") **antes de qualquer chamada de rede**.
2. `begin_connect` pede o código ao GitHub, abre `https://github.com/login/device` pelo `BrowserPort` e devolve o código da pessoa. Nada é guardado ainda.
3. `finish_connect` consulta no ritmo que o GitHub pede (intervalo; `slow_down` soma 5 s), até a pessoa concluir, cancelar (`github.cancelled`), o código expirar (`github.code_expired`) ou o GitHub parar de responder (3 consultas seguidas sem rede). Uma conexão por vez (`github.in_progress`).
4. Concluído, o login é lido (`GET /user`) e a autorização é guardada selada.

O `device_code` é um `Secret` que só existe dentro do serviço; a janela recebe o `user_code` (que a pessoa digita no GitHub) e o endereço de verificação, e só enquanto espera. Um build sem App (`GITHUB_APP_CLIENT_ID` vazio) responde `github.not_configured` e não consulta o GitHub.

### 4. Cofre próprio, fora do Core

`github_integration.json` (schema 1) fica ao lado de `identity_session.json`, fora de qualquer workspace, com os tokens selados com DPAPI. Onde não dá para selar de verdade (fora do Windows, ou sem diretório de dados) **nada é gravado**: a autorização dura até o Cortex fechar e a visão diz `remembered: false` (`github.vault_unavailable` é registrado só pelo código). Registro ilegível dá `github.authorization_unreadable`, o arquivo fica no lugar para diagnóstico e **desconectar o remove**.

### 5. Renovação

O token de acesso dura 8 h e o refresh 6 meses, e **o refresh só vale uma vez**: o par novo é gravado na hora, sob a trava do serviço. A renovação acontece quando restam menos de 60 s e, uma vez, depois de um 401 (se outra chamada já renovou, essa não renova de novo). Renovação **recusada** (ou token sem refresh e recusado) limpa o arquivo e o estado passa a `expired`: a tela mostra "o GitHub não aceita mais a autorização" e oferece **conectar de novo**. Rede fora do ar **não** derruba nada: o token que existe é tentado e a conexão é mantida.

### 6. Desconectar

Remove o arquivo selado e cancela uma conexão em espera. **Não revoga no GitHub**: revogar por API (`DELETE /applications/{client_id}/grant`) exige o `client_secret`, que o app não pode ter. A tela mostra o endereço `https://github.com/settings/apps/authorizations` (e um botão que o abre) para a pessoa revogar lá. O token de acesso já emitido pode valer até 8 h. Não toca checkout, projeto, vínculo nem a conta. Uma Edge Function com o secret que revogue de verdade é a evolução natural (exige deploy e o secret no painel).

### 7. Listar repositórios e branches

`GET /user/installations` e, por instalação com `metadata: read`, `GET /user/installations/{id}/repositories`; branches por `GET /repos/{o}/{r}/branches`. `per_page=100`, no máximo 10 páginas por lista (teto de 1000 linhas, `truncated` quando passa), sem repetidos, ordenado pelo nome. Sem instalação, a lista vem vazia com `installations: 0` e a tela leva a pessoa à página de instalação do App (`github.com/apps/<slug>/installations/new`, aberta por nome: o WebView nunca escolhe o endereço). Todos os nomes de repositório são validados (`is_full_name`) antes de entrar num caminho de URL.

### 8. Vínculo por projeto, sem clone

`github_links.json` (schema 1) guarda, por projeto, `repository_id`, `full_name` e `branch` (nomes, nunca token). Só é aceito quando **um remote da pasta do projeto aponta para o repositório escolhido** (`github.remote_mismatch`): `parse_github_remote` lê `https://`, `ssh://` e `git@github.com:`, só `github.com`, e descarta qualquer credencial da URL. O vínculo nunca altera a pasta; **não há clone, fetch nem checkout** (não há infraestrutura segura para isso e o prompt proíbe clone implícito). Remover o projeto remove o vínculo; a conexão fica.

O estado de um projeto junta duas fontes que **não se misturam**: Git local (branch, `HEAD`, alterações) e GitHub (ponta do branch vinculado). Sem fetch o Cortex só diz se o `HEAD` local é o mesmo commit da ponta remota (`same`/`differs`/`no_local_commit`), nunca "à frente" ou "atrás" do GitHub. Falha de uma fonte aparece no campo dela; as alterações não commitadas vêm só do Git e nunca ficam escondidas.

### 9. Estado local pelo Git, somente leitura

`FsProjectScanner` ganhou `LocalRepositoryPort` e roda o mesmo runner de ADR 0039:
- **Alterações:** `status --porcelain=v2 --branch --untracked-files=all`: arquivo, tipo (adicionado, modificado, removido, renomeado com o caminho antigo, copiado, tipo trocado, não rastreado, conflito), lado (staged/unstaged), upstream e ahead/behind **do último estado conhecido** (sem fetch). Até 500 arquivos (`truncated`).
- **Histórico:** `log -n` (até 50), só o nome do autor, assunto limpo e mascarado.
- **Diff de um arquivo:** só de um caminho da lista **atual** (`repository.path_not_changed` caso contrário), com `:(literal)` e `--no-ext-diff --no-textconv`; sem `HEAD` ou arquivo não rastreado, `--no-index` contra `/dev/null`. Os filtros de arquivo do repositório ficam desligados: um filtro `clean` configurado **não roda** (teste com controle: o Git puro o executa).
- **Limpeza** (`clean_diff`): sequências de terminal removidas, formas de token mascaradas (`Redactor`), **bloco de chave privada trocado por uma linha** do BEGIN ao END, no máximo 256 KiB e 5000 linhas, binário sem linhas; o runner de comandos entrega no máximo 400 caracteres por linha (o resto vira `…` e marca `truncated`); a resposta diz `truncated`, `binary` e `secrets_masked`. Blocos de chave privada incluem `PGP PRIVATE KEY BLOCK`.
- O texto vai **só para a tela** de quem pediu: não é guardado, registrado, nem entregue a agent ou a tool MCP (nenhuma tool nova). Mandar diff ao modelo exigiria autorização contextual, fora desta sessão.

### 10. Erros tipados, todos com saída explícita

| Código | Situação | Saída |
| --- | --- | --- |
| `github.not_configured` | build sem GitHub App, `device_flow_disabled`, credencial do App inválida | nada a fazer do lado da pessoa |
| `github.in_progress` | já há uma conexão esperando | concluir ou cancelar |
| `github.cancelled` | cancelou ou recusou no GitHub | conectar de novo |
| `github.code_expired` | o código expirou | conectar de novo |
| `github.not_connected` | ação remota sem conexão | conectar |
| `github.unreachable` | rede, DNS, TLS ou tempo; a conexão é mantida | tentar de novo |
| `github.authorization_expired` | 401 depois da renovação, ou renovação recusada; o arquivo é limpo | conectar de novo |
| `github.permission_missing` | instalação sem `metadata: read` ou 403 "não acessível pela integração" | revisar o App no GitHub |
| `github.rate_limited` | 403/429 com limite primário ou secundário; diz quantos segundos esperar quando o GitHub diz | tentar de novo depois |
| `github.repository_not_accessible` | 404 no repositório (privado sem o App, ou inexistente) | instalar o App no repositório |
| `github.branch_not_found` | 404 "Branch not found" | escolher outro branch |
| `github.repository_moved` | 301/302/307/308: repositório renomeado ou transferido (nenhum redirecionamento é seguido) | apontar o remote da pasta para o nome novo e vincular de novo |
| `github.remote_mismatch` | nenhum remote da pasta aponta para o repositório | escolher o repositório de onde a pasta foi clonada |
| `github.invalid_link` | nome de repositório ou branch inválido | escolher das listas |
| `github.vault_unavailable` / `github.authorization_unreadable` | cofre indisponível / registro ilegível | conectar de novo / desconectar |
| `github.service_failed` | resposta inesperada | tentar de novo depois |
| `repository.git_missing` / `.not_a_repository` / `.unreadable` / `.path_not_changed` | Git ausente, pasta fora de repositório, Git não leu, caminho sem alteração | instalar o Git / `git init` / atualizar a lista |

Nenhuma mensagem leva token, código do device, e-mail, endereço ou corpo de resposta; um erro de transporte guarda só o **tipo** da falha. Nenhuma chamada se repete sozinha: o retry é um botão. O log só registra `github.connect_started|succeeded|failed|cancelled`, `github.disconnected`, `github.authorization_expired`, `github.linked|unlinked` e o código do erro.

## Matriz de capacidades

| Ação | Fonte | Permissão do GitHub | Escreve? |
| --- | --- | --- | --- |
| Conectar (device flow) | `github.com/login/device` | nenhuma (a pessoa autoriza) | não |
| Listar repositórios | `/user/installations`, `/user/installations/{id}/repositories` | Metadata: read | não |
| Listar ou consultar branch | `/repos/{o}/{r}/branches[/{b}]` | Metadata: read | não |
| Vincular repositório e branch a um projeto | Core (`github_links.json`) + remotes locais | — | só um registro do Cortex |
| Alterações, histórico, diff | Git local | — | não (sem lock, sem escrita) |
| Clone, fetch, commit, push, PR, comentário, CI | — | — | **não implementado** |

## O que foi verificado e o que não foi

- **Verificado:** domínio (matriz de capacidades e permissões, `judge_poll`, `parse_github_remote`, `classify_response`, `clean_diff`); adaptador HTTP contra um servidor falso em `127.0.0.1` (device flow, poll, refresh sem secret, paginação por `Link`, limite primário e secundário, 401, 403, repositório privado, branch removido, rede fora, corpo que não é JSON); Git local contra repositórios reais (limpo, sujo, rename, deleção, não rastreado, sem commit, subpasta, diff grande, segredo, chave privada, filtro `clean` com controle, remote com credencial); cofre DPAPI real no Windows; serviço (conexão, cancelamento, expiração do código, renovação, renovação recusada, offline, desconexão e reautorização, separação login × integração, vínculo com e sem remote); comandos e DTOs do desktop; UI (vitest).
- **Não verificado:** **uma conexão real de ponta a ponta.** Não há GitHub App registrado, então o contrato com o GitHub está **mockado** a partir da documentação (lida em 2026-11-14), não de uma resposta real. Em particular o texto `Branch not found` do 404 de branch não é documentado: é o que a API devolve hoje e, se mudar, o erro vira `github.repository_not_accessible` (ainda recuperável). `url.<base>.insteadOf` não é considerado ao ler remotes. Só Windows foi testado.

## Configuração externa necessária

1. Registrar um **GitHub App** (Settings → Developer settings): marcar **Enable Device Flow**; permissão de repositório **Metadata: Read-only** e nenhuma outra; sem webhook; **User-to-server token expiration** ligada; instalável por qualquer conta.
2. Preencher `GITHUB_APP_CLIENT_ID` (o `Iv1…` do App) e `GITHUB_APP_SLUG` em `crates/cortex-bootstrap/src/lib.rs` e gerar o instalador. O `client_id` é público; **nunca** colocar o client secret nem uma chave privada do App no executável.
3. Até lá o botão de conectar responde `github.not_configured`.

## Limites conhecidos

- O token de acesso emitido pode valer até 8 h depois de desconectar (a revogação é no GitHub).
- Um segundo processo do Cortex lê o mesmo arquivo: como o refresh vale uma vez, uma renovação em um processo invalida o par do outro (cai em `github.authorization_expired`).
- Só `github.com`; Enterprise Server fica de fora. Só repositórios onde o App está instalado e a que a pessoa tem acesso.
- O runner de comandos apara as pontas de cada linha: o diff é lido com `--output-indicator-context=:` (o `:` volta a ser espaço) e perde os espaços finais de cada linha; o Git produz o diff inteiro e só o que cabe nos limites é guardado. Evoluir com um runner que entregue linhas cruas e pare o processo no limite.
- `ahead/behind` é do último estado conhecido do upstream: sem fetch pode estar velho, e a tela diz que nada foi buscado.
- Um refresh perdido entre a resposta do GitHub e a gravação do par novo exige conectar de novo.
- Enquanto uma renovação ou uma chamada espera o GitHub (até 20 s cada), `status()` e `disconnect()` esperam a mesma trava; uma conexão que a janela perdeu de vista (recarga) é cancelada pelo botão que a tela oferece em `github.in_progress`.
- Um 429 ou 5xx do GitHub durante a espera do código conta como "sem rede" (3 seguidas encerram a conexão); um segundo `finish_connect` ao mesmo tempo consulta o mesmo código e não é um uso previsto.

## Handoff para a sessão 07 (beta readiness)

- Registrar o GitHub App e preencher as duas constantes; só então validar **uma conexão real**: consentimento → código → autorização → lista com instalação e sem → branch removido → desconectar → conectar de novo.
- Decidir se vale uma Edge Function que revoga o grant de verdade (precisa do client secret no painel do Supabase) e se o escopo "metadata: read" basta para repositórios privados da organização (a pessoa precisa instalar o App ali).
- O painel de repositório está em Projects; "Check the folder" da primeira tarefa (ADR 0040) continua igual. Mostrar o diff **da Task** (e não da pasta) segue exigindo registrar a base ou um worktree.
- Ações de escrita (commit, PR) continuam fora: exigiriam uma permissão de escrita no App, consentimento próprio e um fluxo específico com aprovação.

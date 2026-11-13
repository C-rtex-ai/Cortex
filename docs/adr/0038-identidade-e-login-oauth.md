# ADR 0038 — Identidade e login: Google e GitHub via Supabase Auth

- **Status:** aceito; implementado (WIT-32).
- **Data:** 2026-11-09
- **Contexto:** o Cortex não tinha noção de pessoa: tudo era local e anônimo. A sessão 02 do plano de contas pede um login **opcional** com Google e GitHub, que dê uma identidade à pessoa sem tocar no que já funciona sem conta (projetos, agents, MCP, colaboração). O desafio é fazer OAuth num app de desktop sem guardar segredo de cliente no executável, sem expor token ao WebView e sem confundir "entrar com o GitHub" com "dar acesso aos repositórios" (isso é a sessão 06).
  - O projeto Supabase que já é o backend do Cortex tem o Supabase Auth (GoTrue), que guarda os segredos de cliente do Google e do GitHub no servidor.
  - Esta decisão foi conferida contra o código do GoTrue (supabase/auth) em 2026-11-09; os fatos usados estão em cada decisão.
  - Fora deste ADR: sincronização de dados entre máquinas, permissões por conta, integração de repositórios, login por e-mail e senha.

## Decisões

### 1. Provedor de identidade: o Supabase Auth que já existe

O Cortex usa o Supabase Auth do projeto existente. Ele fala com o Google e o GitHub, guarda `client id`/`secret` no servidor e entrega ao app uma sessão do próprio Supabase (token de acesso curto, token de renovação rotativo). O app nunca conversa com o Google nem com o GitHub.

### 2. PKCE com redirecionamento por loopback (RFC 8252), `state` no caminho

O app gera um `state` e um `code_verifier` (segredos de 64 hex), sobe um ouvinte em `127.0.0.1:<porta efêmera>` e abre o navegador do sistema em `/auth/v1/authorize` com `redirect_to=http://127.0.0.1:<porta>/callback/<state>` e `code_challenge` (S256). O `state` fica no **caminho** porque o GoTrue reordena e recodifica a query na volta, mas mantém o caminho. O ouvinte compara o caminho em tempo constante, aceita **uma** resposta válida, ignora com 404 qualquer outra (caminho ou `state` errado, requisição malformada, `code` e `error` juntos, nenhum dos dois) e continua esperando. Depois da troca (`grant_type=pkce`) o ouvinte fecha. Fatos do GoTrue: um `redirect_to` loopback `http://127.0.0.1:<qualquer porta>/<qualquer caminho>` é aceito sem lista de permitidos; o estado do fluxo vale 300 s; o `code` só serve uma vez.

Defesa extra: depois da troca, o adaptador confere no JWT de acesso (sem checar assinatura, porque o canal é TLS para o nosso serviço e o servidor revalida em `/user`) que `iss` é `<AUTH_URL>/auth/v1`, que `aud` é `authenticated` e que `sub` é o `user.id`; qualquer diferença vira `auth.service_failed`.

### 3. Nenhum segredo de cliente no app; a chave publishable é pública por desenho

O executável leva só a URL do projeto e a chave **publishable** (`sb_publishable_…`), enviada como `apikey`. Ela é pública por desenho e não dá poder além do que a política do projeto já dá a qualquer visitante; não é tratada como segredo. Segredos do Google e do GitHub existem só no painel do Supabase. A redação de logs ganhou os prefixos `sb_secret_`, `ya29.` e `GOCSPX-` por precaução.

### 4. HTTP e tokens só em Rust; CSP inalterada

Toda chamada de rede do login e todo token ficam no processo Rust. O WebView só recebe um `AccountDto` sem token (estado, nome, e-mail, métodos de entrada, `remembered`, `expired`) e só pede ações por comandos do Tauri; a CSP do WebView não mudou e não ganhou nenhum host. Tokens não vão a log, URL, argumentos ou ambiente de processo, nem a CLIs de agents. O `provider_token` e o `provider_refresh_token` que o GoTrue devolve são **descartados** no adaptador (nunca guardados nem lidos para um campo mantido). O navegador abre por `rundll32 url.dll,FileProtocolHandler` sem shell, só para `https://`, e a URL nunca é logada. A página que o ouvinte devolve é fixa, sem script e sem ecoar a requisição (`default-src 'none'`, `no-store`, `no-referrer`).

### 5. Cofre fora do Core: `identity_session.json` selado com DPAPI

A sessão vive **fora do Core**, ao lado do histórico de workspaces (como o `BetaAccessStore`): sobrevive à troca de workspace e não é lida por nenhum agent. O registro (`identity_session.json`, schema 1) guarda os dois tokens selados com DPAPI, a expiração e o perfil. Fora do Windows o DPAPI cairia em `plain:`; o cofre **recusa persistir** (`auth.vault_unavailable`) e a sessão fica só em memória (`remembered: false`). Registro corrompido ou impossível de abrir dá `auth.session_unreadable` com a remediação "entre de novo", e o arquivo fica no lugar para diagnóstico; `clear()` o remove.

### 6. Escopos exatos

- **GitHub:** `user:email`, o padrão do GoTrue.
- **Google:** `email profile` (mais `openid`), o padrão do GoTrue.
- O Cortex **não passa** parâmetro `scopes`, e `login_scope_allowed` (domínio) rejeita qualquer escopo fora dessa lista (GitHub: `read:user`, `user:email`). Nunca `repo`, `public_repo`, `read:org`, `workflow`, `write:*`, `admin:*`, `gist`.

### 7. Entrar com o GitHub não é a integração de repositórios

O login só diz **quem é a pessoa**. Acesso a repositórios é outra permissão, pedida só quando a pessoa conectar um repositório (sessão 06), com o próprio consentimento e os próprios escopos. A visão da conta sempre informa `githubRepositories: "not_connected"` e nada aqui guarda um token do GitHub.

### 8. Vínculo manual e proteção do último método

Na conta, a pessoa pode **vincular** outro provedor e **desvincular** um. O vínculo usa `/user/identities/authorize` (exige o *manual linking* ligado no servidor), volta com um `code` e a troca devolve uma sessão nova **do mesmo usuário**; se vier outro usuário, o resultado é rejeitado (`auth.account_mismatch`) e a sessão anterior é mantida. Desvincular é recusado quando é o único método (`may_unlink` no cliente e `single_identity_not_deletable` no servidor viram `auth.last_method`). O GoTrue também **vincula sozinho** quando o e-mail verificado pelo provedor coincide com o de uma conta existente: entrar com o GitHub pode cair na conta criada antes com o Google. Isso é esperado.

### 9. Renovação e revogação

O token de acesso dura 3600 s. A renovação vem sob demanda, quando restam menos de 60 s (`REFRESH_MARGIN_MILLIS`); a rotação do token de renovação está ligada, então o novo par é gravado a cada renovação. Renovação **recusada** (`refresh_token_not_found`, `refresh_token_already_used`, `session_not_found`, `session_expired`) limpa a sessão local e marca `expired` (`auth.session_expired`). Rede fora do ar **não** derruba a sessão: a visão local é mantida. Sair revoga no servidor (`logout?scope=local`) em melhor esforço e **sempre** limpa o local; nunca mexe em dados de projeto.

### 10. Login opcional

Nenhuma função local consulta a conta. Sem login, o Cortex funciona como antes; o menu de conta e Settings → My Account só oferecem entrar.

## Matriz de estados

| Situação | Resultado | Código de erro |
| --- | --- | --- |
| Entrar, provedor desligado no servidor | nada abre no navegador | `auth.provider_unavailable` |
| Entrar, já há uma tentativa em curso | recusado | `auth.in_progress` |
| Entrar, rede/DNS/TLS/tempo | sem sessão nova | `auth.unreachable` |
| Entrar com sucesso | sessão salva, `signed_in` (troca de conta só depois do sucesso) | — |
| Callback com caminho/`state` errado ou malformado | 404, segue esperando | — |
| Callback com `error=access_denied` sem `error_code` | página de falha | `auth.cancelled` |
| Callback com outro erro (`error_code` tem prioridade) | página de falha | `auth.callback_failed` (colisão: `auth.identity_in_use`; provedor desligado: `auth.provider_unavailable`) |
| Pessoa cancela na janela do Cortex | ouvinte fecha | `auth.cancelled` |
| Ninguém responde em 5 min, ou `flow_state_expired`/`flow_state_not_found` | ouvinte fecha | `auth.timed_out` |
| Troca/perfil falha depois da página "Done" | sessão anterior mantida | `auth.service_failed` (ou `auth.unreachable`) |
| Vincular sem sessão | recusado | `auth.not_signed_in` |
| Vincular provedor já vinculado | recusado | `auth.already_linked` |
| Vincular, *manual linking* desligado (404 `manual_linking_disabled`) | recusado | `auth.linking_unavailable` |
| Vincular, conta do provedor pertence a outro Cortex (`identity_already_exists`) | recusado | `auth.identity_in_use` |
| Vincular, e-mail não confirmado pelo provedor (`email_not_confirmed`) | recusado | `auth.email_not_confirmed` |
| Vincular, volta outro usuário | rejeitado, sessão anterior mantida | `auth.account_mismatch` |
| Desvincular o último método | recusado | `auth.last_method` |
| Desvincular identidade inexistente | recusado | `auth.identity_not_found` |
| Token expira, renovação aceita | segue `signed_in`, par novo gravado | — |
| Token expira, renovação recusada | sessão local limpa, `expired: true` | `auth.session_expired` |
| Token expira, sem rede | sessão local mantida | — |
| Sair | servidor revogado em melhor esforço; local sempre limpo | — |
| Gravar fora do Windows / cofre indisponível | sessão só em memória, `remembered: false` | `auth.vault_unavailable` |
| Registro ilegível | arquivo mantido, pedido para entrar de novo | `auth.session_unreadable` |
| Navegador não abre | sem tentativa | `auth.browser_failed` |

As mensagens de erro nunca contêm token, `code`, e-mail, nome, id de usuário nem URL com `code`. O log registra só `identity.sign_in_started|succeeded|failed|cancelled`, `identity.signed_out`, `identity.linked`, `identity.unlinked`, `identity.session_expired`, com `provider` e o código de erro.

## Alternativas descartadas

- **PKCE direto nos provedores (Google/GitHub).** Exige `client secret` no app: o do Google é obrigatório mesmo para app de desktop, e o do GitHub também. Um segredo dentro do executável não é segredo.
- **Device flow do GitHub.** Evita o segredo, mas só resolve o GitHub: o Google ficaria sem saída, e teríamos dois fluxos para manter.
- **`fetch` no WebView.** Expõe tokens ao renderer (e a qualquer script que rode nele) e exigiria abrir a CSP para hosts de autenticação.
- **Rota no servidor MCP local como callback.** Acopla o login ao ciclo de vida do MCP (que pode estar desligado ou reiniciar) e mistura a credencial por sessão dos agents com um fluxo de identidade da pessoa.

## Configuração externa necessária

No painel do Supabase (projeto de produção), antes de o login funcionar:

1. Authentication → Providers: habilitar **Google** e **GitHub** com `client id` e `client secret` de cada provedor (a URL de retorno que o provedor pede é a do próprio Supabase, `…/auth/v1/callback`).
2. Authentication → Sign In / Providers: habilitar **Allow manual linking** (sem isso, vincular e desvincular dão `auth.linking_unavailable`).
3. Considerar desabilitar o cadastro por e-mail se não for usado, para a superfície ser só Google e GitHub.
4. Nenhuma lista de URLs permitidas é necessária para `127.0.0.1`: o GoTrue aceita loopback em qualquer porta e caminho.

Enquanto o item 1 não for feito, `GET /auth/v1/settings` devolve `google=false` e `github=false` e o app responde `auth.provider_unavailable` — o comportamento esperado.

## O que foi verificado e o que não foi

- **Verificado:** o comportamento do GoTrue (redirecionamento loopback, parâmetros e códigos de erro, rotação de renovação, `logout`, vínculo e desvínculo) foi conferido no código-fonte do supabase/auth em 2026-11-09, e `/auth/v1/settings` do projeto real foi consultado. Domínio (julgamento do callback, política de escopo, `may_unlink`, renovação), aplicação (com fakes), adaptadores (servidor HTTP falso em `127.0.0.1`, ouvinte loopback real, cofre em arquivo), comandos e janela (vitest) cobrem o contrato.
- **Não verificado:** um login real de ponta a ponta. **Não há credenciais OAuth reais** (Google e GitHub ainda não estão habilitados no projeto), então o contrato com o GoTrue está **mockado**: as respostas do servidor falso seguem o que o código-fonte mostra, não o que um provedor devolveu. O vínculo real, a colisão de identidade e o e-mail não confirmado também não foram exercitados com provedor real. Só Windows foi testado.

## Limites conhecidos

- O login só funciona depois da configuração externa acima.
- Sem Windows não há persistência: a sessão vive na memória e a pessoa entra de novo a cada partida.
- A cada tentativa há uma janela de 5 min; o navegador pode mostrar o fim do fluxo (redirecionamento ao `SITE_URL`) antes de o app dar `auth.timed_out`.
- Um segundo processo do Cortex lê o mesmo registro: não há coordenação da rotação do token de renovação entre processos, e uma renovação em um invalida o par do outro (cai em `auth.session_expired`).
- Entrar com um provedor pode cair numa conta criada com outro (vínculo automático por e-mail verificado).
- O avatar não é guardado; o perfil tem nome, e-mail e métodos de entrada.

## Handoff para a sessão 06 (repositórios)

- Esta sessão **não guarda** token do GitHub e não pede escopo de repositório; `githubRepositories` é sempre `not_connected`.
- A integração de repositórios é uma autorização à parte: escopos próprios, consentimento próprio, cofre próprio. Pode reutilizar o ouvinte loopback, o `BrowserPort` e o padrão PKCE, mas **não** a sessão do Supabase nem os tokens do login.
- A sessão 06 deve decidir o provedor de token (GitHub App ou OAuth App), onde fica o segredo (servidor, nunca o app) e como a visão da conta troca `not_connected` por um estado real.

## Atualização (2026-11-09) — avatar e troca de conta

- **Avatar.** O perfil passa a guardar `avatar_url` (de `user_metadata.avatar_url`, senão `picture`), mas só quando é `https://` e o host é exatamente um de `lh3`–`lh6.googleusercontent.com` ou `avatars.githubusercontent.com` (sem user-info, porta ou `\`); o registro antigo sem o campo continua carregando, e um valor fora da lista é descartado na leitura. A imagem é buscada só em Rust (`AvatarPort`, `crates/cortex-infrastructure/src/avatar.rs`): host revalidado, nenhum redirecionamento seguido, 10 s de limite, no máximo 512 KiB, e o tipo decidido pelos bytes iniciais (PNG, JPEG, GIF ou WebP; SVG e o resto são recusados com `auth.avatar_unavailable`). A janela recebe só um `data:` URI pelo comando `account_avatar` (cache em memória por endereço; falha vira `null` e é registrada só pelo código, nunca pelo endereço). A CSP ganha apenas `data:` em `img-src`; nenhum host de avatar entra nela. Isso substitui o limite "o avatar não é guardado" acima.
- **Trocar de conta.** O endereço de entrada leva `prompt=select_account` (o Supabase Auth repassa ao provedor; verificado com o Google), para o provedor mostrar o seletor de contas em vez de reaproveitar a própria sessão. Quando uma entrada dá certo havendo outra sessão, a sessão nova é guardada e a antiga é revogada no serviço (`/logout?scope=local` com o token antigo), em melhor esforço e fora da trava; uma falha é registrada só pelo código e nunca devolvida. Entrar de novo com a mesma conta apenas substitui a sessão. Não há várias contas guardadas.
- **Compatibilidade para trás.** Uma versão anterior do app não lê um registro que já tenha `avatar_url` (o registro é estrito) e pede para entrar de novo.

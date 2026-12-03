# ADR 0059 — Várias contas de Claude Code e Codex, com troca automática

- **Status:** aceito (WIT-60)
- **Data:** 2026-12-02
- **Contexto:** o Cortex usava só o login de cada CLI. A pessoa quer cadastrar várias contas próprias, ver a cota de cada uma e deixar o Orquestrador continuar trabalhando quando uma conta chega ao limite. O pedido foi portar o ccswap (<https://github.com/errhythm/ccswap>, commit c05a841, MIT) para dentro do Cortex, sem depender de uma instalação externa dele.

## Decisões

1. **Uma conta é uma pasta de configuração da própria CLI.** `CLAUDE_CONFIG_DIR` para o Claude Code e `CODEX_HOME` para o Codex, em `<dados>/accounts/<runtime>/<id>/`. A própria CLI faz o login nela, numa janela de console nova (`claude auth login`, `codex login`). Trocar de conta é iniciar a próxima sessão com outra pasta; nenhuma credencial é copiada, movida ou sobrescrita. Por isso sessões simultâneas com contas diferentes funcionam sem disputa.
2. **O login padrão não é tocado.** Ele aparece como `default-<runtime>`, sem pasta própria. O Cortex nunca o move, copia, remove nem renova.
3. **Sem conta cadastrada, nada muda.** Nenhuma credencial é lida e as sessões começam como antes.
4. **Segredos ficam onde a CLI os grava** (`.credentials.json`, `auth.json` com `cli_auth_credentials_store = "file"`), dentro do perfil do usuário do Windows e protegidos por ele. O Cortex não os cifra de novo: a CLI precisa lê-los. O registro `accounts` do Cortex não guarda segredo, e logs, erros, DTOs e ferramentas MCP também não.
5. **O que a pasta da conta compartilha com o padrão:** configurações, instruções, skills, comandos e regras (arquivos por cópia, pastas por junção) e os servidores MCP do Claude Code. Variáveis que fariam a sessão entrar como outra pessoa (`ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, as de token OAuth e as equivalentes do Codex) são removidas.
6. **Cota.**
   - Claude: `GET https://api.anthropic.com/api/oauth/usage` com o access token da conta. Um token vencido é renovado em `platform.claude.com/v1/oauth/token`, com o client id público do Claude Code, **somente** em conta gerenciada pelo Cortex e sem sessão rodando nela; o novo token é gravado antes do uso.
   - Codex: o app-server do próprio Codex, rodando na pasta da conta. O Cortex não envia nem renova token do Codex.
   - Leitura a cada 5 min; 1 min perto do limiar; 10 min com a conta esgotada; 3 min depois de uma falha.
7. **Seleção e troca (portadas de `autoswitch.py`, `poll_policy.py`, `session.py`).** Uma sessão usa: a conta fixada do Agent; senão a selecionada, enquanto estiver abaixo do limiar; senão a de mais folga e menos sessões. Padrões: limiar 90 %, histerese 10 pontos, cooldown 5 min, estratégia `best` (ou `consume-first`).
8. **Um turno em andamento nunca é interrompido.** Só um Agent `READY` em modo estruturado é movido, encerrando a sessão e abrindo outra. Falha por limite ou por login recusado tira a conta da rotação e oferece a recuperação "trocar de conta" na Task.
9. **O Orquestrador enxerga as contas** pela ferramenta MCP `list_accounts` (conta, runtime, folga, estado do login, disponibilidade, motivo, reset, selecionada, próxima, Agents; sem e-mail; um Agent só vê os Agents do próprio projeto) e o Router não entrega Task a um Agent cuja conta não pode recebê-la.
10. **Superfície.** Página **CLI usage**: adicionar, entrar, selecionar, ligar/desligar, remover, fixar por Agent, limiar e troca automática. Só o desktop altera contas; o MCP só lê.
11. **Licença.** O texto MIT do ccswap está em `third_party/ccswap/LICENSE`, vai no instalador (`bundle.resources`) e cada arquivo portado traz o cabeçalho com os dois copyrights.

## O que muda em relação à ADR 0042

A ADR 0042 recusou chamar o endpoint OAuth de uso do Claude com o token de `.credentials.json`. Esta ADR faz essa chamada: para cada conta cadastrada e, desde a revisão de 2026-12-02 abaixo, para o login padrão no card do Claude Code. Riscos aceitos: o endpoint não é documentado e pode mudar; usar o token de assinatura fora da CLI e alternar contas para continuar além de um limite pode contrariar os termos do provedor.

## Revisão de 2026-12-02: o card do Claude Code lê a cota ao vivo

O card vinha só do arquivo que o status line grava, que envelhece sem uma sessão interativa, e a sonda do início (ADR 0053) vinha estourando o prazo: a pessoa via números de um dia antes e um **Refresh** sem efeito.

- O card pergunta a cota à Anthropic com o access token do login padrão, **mesmo sem conta cadastrada**, a cada 2 min enquanto a página pede e a cada Refresh. Nunca renova esse token. Isso revoga, só para o login padrão do Claude, o "nada é lido" da decisão 3.
- O status line só substitui uma leitura que falhou quando tem menos de 10 min e é mais novo que a última resposta. Senão o card mantém a última leitura com o motivo da falha, ou mostra só o motivo.
- O botão Refresh fica "Refreshing…" até as leituras terminarem.
- Verificado em 2026-12-02 com o login real desta máquina (`the_default_login_of_this_machine_is_read_live`, ignorado por padrão).
- Limite: com o token vencido (Claude Code parado há horas) não há leitura ao vivo até o Claude Code rodar de novo; a sonda do início continua como estava.

## O que não foi portado

Troca do login global (reescrever as credenciais do padrão), contas por setup token ou API key, warmup de janelas, limites por modelo, Antigravity, TUI, daemon, menubar e exportação/importação de contas.

## Limites conhecidos

- Trocar de conta reinicia a sessão do Agent: a conversa da CLI não atravessa a troca.
- Agents em modo terminal nunca são movidos sozinhos; um orquestrador parado não é movido por antecipação.
- O planner (`claude -p`) usa o login padrão.
- Duas instâncias do Cortex em workspaces diferentes compartilham o registro de contas; a última escrita vence.
- Plugins são privados de cada conta; um servidor MCP removido do padrão continua na conta.
- Remover uma conta apaga a pasta, sem chamar `auth logout`.
- Login real e endpoints dos provedores não foram exercitados nos testes: tudo é simulado.

## Alternativas recusadas

- **Chamar o `ccswap` instalado:** dependência externa, recusada no pedido.
- **Trocar as credenciais do login global como o ccswap faz:** mudaria o login que a pessoa usa fora do Cortex e não permite contas simultâneas.
- **Guardar tokens em um cofre do Cortex e injetá-los por variável:** duplicaria a autenticação e deixaria dois donos para o mesmo refresh token.

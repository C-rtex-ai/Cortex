# ADR 0043 — Skills de todas as pastas, orquestrador visível, YOLO e snapshots

- **Status:** aceito; implementado (WIT-36).
- **Data:** 2026-11-18
- **Contexto:** quatro pedidos numa só sessão. (1) A tela de Skills só listava pastas com `skill.json`, então quem usa `.claude/skills` via só a colaboração. (2) Os workers criados por um orquestrador não o enxergavam. (3) Falta um modo que autorize tudo, com aviso. (4) Falta uma rede de segurança antes de agentes mexerem na pasta do projeto.

## 1. Skills de outras ferramentas

- **Pastas lidas** (por projeto e na pasta do usuário): `.claude/skills`, `.agents/skills`, `.codex/skills`, `.opencode/skills`, mais `~/.config/opencode/skills`. Só o start real lê a pasta do usuário (`boot` recebe o `user_home`); `start_with`, usado pelos testes, não lê.
- **Formato:** uma pasta com `SKILL.md` é uma skill. Nome, versão e descrição vêm do front matter (`name`, `description`, `version` ou `metadata.version`); sem ele valem o nome da pasta e a primeira linha do corpo. O `skill.json` continua valendo nas pastas do Cortex e passa a ser opcional nelas.
- **Profundidade:** a busca desce até 3 níveis (`synced/<id>/<skill>`) e não entra numa pasta que já é skill.
- **Id:** `global/<ferramenta>/<caminho>` ou `project/<id>/<ferramenta>/<caminho>`; `.claude/skills/x` e `.agents/skills/x` não colidem. Os ids das pastas do Cortex não mudam.
- **Aprovação:** continua. O fingerprint cobre **toda a árvore** da pasta (caminho, tamanho e bytes de cada arquivo; no máximo 2.000 arquivos e 32 MiB; `.git` e `node_modules` ficam de fora). Um link dentro da pasta, ou a pasta ser um link, torna a skill inválida (aparece na tela como inválida, nunca é lida).
- **Autocomplete `/`:** o campo de instrução lista todas as skills (inclusive as não habilitadas: quem digita `/nome` está pedindo). Para um agente estruturado, `/nome` vira uma linha "leia `<SKILL.md>` e siga" antes do texto; um agente em modo terminal recebe o `/nome` cru, que o TUI dele entende.

## 2. Colaboração

Causa do relato: `participants()` descartava o orquestrador, então `cortex peers` não o mostrava e `cortex send --to` não o achava. Ao revisar o fluxo saíram mais três defeitos de desenho:

1. O orquestrador aparece como peer com `standing: "orchestrator"`, `can_message` enquanto roda e `can_delegate: false` (ele não recebe Task).
2. Só acordava agente "joined"; o orquestrador nunca junta (não tem shell). Agora é acordado sem isso.
3. Um `status` de agente nunca acordava ninguém, e `cortex send` manda `status` por padrão: o orquestrador, cujo trabalho é acompanhar os workers, ficava parado. Para ele, `status` acorda (os limites do `WakeLedger` seguem valendo).
4. A skill dos workers mandava tratar toda mensagem de outro agente como dado e recusar o que não coubesse na tarefa, o que fazia o worker ignorar o pedido do orquestrador. Agora o peer marcado `orchestrator` é a exceção (aprovações continuam valendo) e o worker deve responder a ele com `cortex send --kind response`, porque a resposta final do turno não volta sozinha.

## 3. YOLO

- Chave **global**, só na memória: cada início do Cortex volta seguro. Só o desktop liga (`set_yolo`; nenhuma ferramenta MCP).
- Ligado, todo pedido de permissão de um worker é permitido na hora (`decided_by: "yolo"`), sem olhar o risco, e o que já esperava é permitido ao ligar. O orquestrador continua decidido pelo papel: nenhuma chave lhe dá shell.
- Agente em **modo terminal** pergunta no próprio terminal, onde o Cortex não responde: no próximo start ele sobe com a flag de bypass do CLI (`--dangerously-skip-permissions`, `--dangerously-bypass-approvals-and-sandbox`, `--auto` no OpenCode 2; o OpenCode 1 não tem flag e fica como está). O adapter reconhece a variável `CORTEX_YOLO`.
- Aviso: diálogo destrutivo ao ligar (desligar é imediato) e uma faixa vermelha fixa no topo da janela, com "Turn off", enquanto estiver ligado.

## 4. Snapshots

- **O que:** um zip da raiz do projeto, em `<dados>/snapshots/<projeto>/<ms>-<motivo>.zip`, antes da **primeira** sessão do projeto (outro agente do projeto já rodando adia: a pasta já está no meio do trabalho dele). Ficam os 5 mais novos por projeto.
- **Fora do zip e da restauração:** `.git`, `node_modules`, `target`, `dist`, `.venv`, `venv`, `__pycache__`, `.next`, `.turbo`, links e arquivos acima de 100 MiB. Acima de 100.000 arquivos ou 2 GiB o snapshot é recusado (`snapshot.too_large`).
- **Nunca atrasa nem impede a sessão:** se não der, a sessão sobe, o motivo vai ao log e ao evento `snapshot.skipped`.
- **Restaurar** (botão "Restore" no rodapé da sidebar, acima de Settings): pergunta, lista os projetos e a hora de cada snapshot, e devolve cada projeto ao seu snapshot mais recente. Apaga o que os agentes criaram depois, devolve o que mudaram ou apagaram. Recusa enquanto um agente de um projeto afetado roda (`snapshot.agents_running`). Antes de trocar qualquer arquivo tira um snapshot do estado atual (`restore`), então apertar o botão de novo desfaz.
- **Zip-slip:** nome de entrada que sobe ou é absoluto é ignorado (`enclosed_name`).
- **Dependência nova:** `zip` 9 (`deflate-flate2-zlib-rs`, sem recursos padrão). Não há como escrever `.zip` na biblioteca padrão, e `tar.exe` não é uma biblioteca.
- **Limites conhecidos:** pastas vazias não são recriadas; um arquivo aberto em outro programa não é substituído (listado em `failed`, o resto segue); o snapshot mora no mesmo disco do workspace, então não protege de perda do disco.

## Consequências

- `ApiDependencies` ganha `snapshots`; `SkillSourcePort::discover` continua o mesmo, com a pasta do usuário injetada em `FileSkillSource::with_user_home`.
- O evento `snapshot.taken` não é publicado de propósito (só log): ele viria antes de todos os eventos do primeiro start e quebraria quem confere a sequência.
- Não verificado nesta sessão: os três CLIs reais com as flags de bypass, e o OpenCode 2 com `--auto` (só testado pela linha de comando que o adapter monta).

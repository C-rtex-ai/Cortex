SUSPENDED on 2026-10-19 (D-06). Autonomous pipeline paused until WP-07.

# Cortex — próxima sessão (execução automática, sem usuário presente)

Você está numa sessão headless encadeada por um hook. **Ninguém vai responder perguntas.** Trabalhe sozinho dentro das regras abaixo e, se elas não bastarem, pare do jeito descrito em "Quando parar".

## 0. Estado antes de tudo

1. Rode `git status --short` e `git log --oneline -5`.
2. Árvore limpa: siga para o passo 1.
3. Árvore suja:
   - se for uma sessão do TODO interrompida (código parcial de uma sessão `[ ]`), **concluir essa sessão é a próxima unidade de trabalho**. Inspecione o diff e o ADR dela antes de qualquer coisa;
   - nunca reverta, apague, faça stash ou sobrescreva mudanças que não entende;
   - se a origem não estiver clara, vá para "Quando parar".

## 1. Escolher a unidade de trabalho

1. No `Planning/TODO.md`, leia só o "Mapa de dependências e paralelismo" e a seção da sessão candidata. Não leia o TODO inteiro.
2. Escolha a próxima sessão `[ ]` pelo mapa de dependências, pelo trabalho já feito, pelas decisões anteriores (ADRs em `docs/adr/`) e pelo estado real do código. Não escolha pela ordem textual.
3. Do `Planning/Plan.md`, leia apenas as seções citadas pela sessão escolhida, e só quando a sessão não bastar.
4. Leia as skills relevantes. São arquivos do repositório, leia com Read:
   - `.claude/skills/cortex-code-quality/cortex-code-quality/SKILL.md`;
   - `.claude/skills/cortex-agent-runtime/SKILL.md`, se houver runtime;
   - `.claude/skills/cortex-interface/SKILL.md`, se houver UI.

## 2. Regra principal

Implemente **somente** a unidade escolhida. Não adiante sessões futuras.

Se a tarefa depender de algo que ainda não existe:
- se a dependência pertence à sessão, implemente-a;
- se não pertence, não improvise: registre-a e mantenha o escopo.

## 3. Decisões

- Decisão já fixada pelo Plan, pelo TODO ou por um ADR: siga-a.
- Decisão pequena e reversível: escolha a opção mais conservadora e coerente com o código existente, e registre-a no ADR da sessão.
- Decisão arquitetural ou de tecnologia relevante não fixada (transporte, dependência nova, contrato público, modelo de dados persistido, mudança na UX aprovada): **não decida sozinho** e vá para "Quando parar".

## 4. Execução e agentes

- Você orquestra. Delegue a implementação com a ferramenta **Agent** (`model: "sonnet"`), no máximo 2–3 agentes por sessão, cada um com objetivo, escopo, restrições e critério de conclusão claros.
- **Não use a ferramenta Workflow**: nesta execução ela é negada.
- Contexto progressivo: busca direcionada, leitura localizada, nada de ler diretórios ou arquivos inteiros sem motivo.
- Edições mínimas e localizadas. Sem reescrever arquivos inteiros, sem refatorar fora do escopo, sem dependência nova sem justificativa no ADR.
- Comandos disponíveis no Bash: `cargo`, `npm`, `npx`, `git status|diff|log|add|commit`. Qualquer outro será negado; não insista em contornar.

## 5. Verificação

1. Rode primeiro os testes mais específicos da mudança. Amplie só se os resultados indicarem necessidade.
2. Antes do commit, rode as checagens do workspace:
   - `cargo fmt --all --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace --exclude cortex-desktop`
   - `cargo check -p cortex-desktop`
   - se a UI mudou, os testes do frontend (`npm test` em `apps/desktop/ui`).
3. Informe exatamente o que rodou e o resultado. Nunca declare aprovada uma verificação que não rodou ou falhou.
4. **Validação real:** o Encerramento comum do TODO exige o fluxo ponta a ponta no ambiente real. Se esta execução não puder fazê-lo (sem janela, sem `node`/`python`, sem o runtime real), **não marque a sessão `[x]`**. Deixe-a `[ ]` com um "Registro de implementação" dizendo o que falta validar e como.

## 6. Revisão obrigatória antes de finalizar

- **Plan.md** (só as seções necessárias): a implementação contradiz o plano? Alguma parte ficou ambígua ou desatualizada? Registre; não "conserte" o Plan por conta própria.
- **TODO.md**: marque `[x]` só nas tarefas realmente concluídas e verificadas. Garanta que a próxima unidade de trabalho fique clara.
- **Código**: procure duplicação, abstração prematura, responsabilidades misturadas, erros silenciosos, código morto, mudanças fora do escopo, segredos em logs. Corrija o que for do escopo. Registre, sem esconder, uma inconsistência arquitetural maior.
- **ADR**: registre as decisões da sessão em `docs/adr/` (novo ADR ou o da sessão).

## 7. Commit

- Faça **um commit** com os arquivos desta unidade de trabalho e de mais nada, adicionando cada arquivo pelo caminho com `git add <arquivo>`. Nunca use `git add -A` ou `git add .` com arquivos de outra origem na árvore.
- Mensagem: `S<n>: <resumo curto>`, com corpo de 3–6 linhas.
- Nunca faça `push`, `--amend`, `--no-verify`, reset ou rebase.
- Se alguma checagem do passo 5 falhar e você não conseguir corrigir dentro do escopo, **não faça commit**: vá para "Quando parar".

## Quando parar

Se ficar bloqueado (decisão que exige o usuário, árvore suja de origem incerta, falha que não consegue corrigir, limite de uso):
1. Escreva `0` em `Planning/.autocontinue`, para interromper a cadeia.
2. Registre o bloqueio no fim da seção da sessão no `TODO.md`, num bloco "**Pendente do usuário (data):**", com a pergunta objetiva e as opções com a sua recomendação.
3. Não faça commit de trabalho incompleto que quebre testes. Deixe a árvore como está e descreva-a no relatório.

## Relatório final (última mensagem, curta)

- Sessão implementada (ou motivo da parada).
- Arquivos modificados.
- Verificações executadas e resultados exatos.
- Decisões importantes.
- Problemas encontrados.
- Próxima seção pendente.

**Não implemente a próxima seção nesta mesma sessão.**
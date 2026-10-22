# Cortex — Sprint de orquestração (16 sessões)

Pacote portátil de execução para o repositório `arturjoaodaros-dev/Cortex`.

## Ponto de retomada

As sessões 01–04 estão concluídas e preservadas. O `Planning/TODO.md` registra que a sessão 04 acrescentou quatro testes ao WP-07 e corrigiu uma corrida em `orphans.rs`. A sessão 05 é a próxima. A validação no app e a repetição real do WP-06 continuam como trabalho de integração dentro da sessão 05; não constituem sessão exclusiva de validação.

Este pacote não altera o repositório nem reescreve histórico/código concluído. Abra os arquivos do pacote no agente de código; execute somente uma sessão por vez, na ordem numerada.

## Conteúdo

- `SPRINT.md`: plano definitivo, limites, arquitetura-alvo, dependências e definição de pronto.
- `PROMPT_BASE.md`: instruções comuns a todas as sessões.
- `sessions/S05.md` a `sessions/S16.md`: prompts de implementação individuais.

## Uso

1. Abra o Cortex e confira se a árvore corresponde ao snapshot atual. O prompt exige confirmar o estado real antes de agir.
2. Envie ao agente o conteúdo integral de `PROMPT_BASE.md` e do prompt da sessão escolhida.
3. Não pule sessões nem execute prompts em paralelo. O resultado e o handoff de cada uma alimentam a seguinte.
4. Se o estado real divergir do snapshot, adapte o escopo preservando o trabalho existente; não assuma que um arquivo ou API continua igual.

Idioma dos documentos e relatórios: português. Identificadores do código permanecem em inglês.

# Cortex S14 — Simplification

Seis prompts independentes para executar a sprint em sequência, um por dia. Cada agente deve inspecionar o estado atual do repositório antes de alterar código, respeitar sua arquitetura e registrar evidências. Não iniciar o dia seguinte com bloqueadores ou decisões pendentes do anterior sem resolvê-los.

## Sessões

1. `S14-D1-auditoria.md` — auditoria de interface, fluxos e funcionalidades.
2. `S14-D2-arquitetura-de-navegacao.md` — consolidar a arquitetura em cinco áreas.
3. `S14-D3-implementacao-da-navegacao.md` — implementar navegação e organização aprovadas.
4. `S14-D4-funcionalidades-incompletas.md` — corrigir, integrar ou retirar recursos sem valor funcional.
5. `S14-D5-fluxo-principal.md` — concluir o fluxo de projeto, tarefa, execução e revisão.
6. `S14-D6-regressao-ux-estabilidade.md` — corrigir regressões e validar a sprint ponta a ponta.

## Guardrails da sprint

- Simplificar a experiência sem expandir o escopo do produto: não adicionar integrações, modelos ou módulos.
- Preservar orquestração, compatibilidade com CLIs, roteamento automático KEV-4B e controles de permissões.
- Não declarar funcionalidade pronta com base apenas em aparência; confirmar o fluxo real e cobrir com os testes existentes ou testes apropriados.
- Evitar mudanças destrutivas, migrações irreversíveis e remoções sem verificar dependências e caminhos de compatibilidade.
- Manter a interface direta e legível, sem excesso de cards, gradientes ou elementos decorativos.


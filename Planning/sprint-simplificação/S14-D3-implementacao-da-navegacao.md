# S14 · Dia 3 — Implementar navegação e organização

## Objetivo

Implementar a navegação aprovada em cinco áreas, integrando as telas existentes com alterações incrementais e preservando rotas, estado, acesso e funcionalidades que já funcionam.

## Instruções

1. Antes de editar, leia as instruções do repositório, o estado Git, a auditoria do Dia 1 e as decisões do Dia 2. Inspecione os componentes e rotas atuais; não assuma que o diagnóstico está atualizado.
2. Implemente Workspace, Activity, Control, Extensions e Settings na estrutura e nos padrões existentes. Reutilize componentes, tokens visuais e mecanismos de roteamento; evite criar outra camada de navegação se a existente puder ser adaptada.
3. Mapeie as páginas para os destinos definidos. Preserve deep links e destinos CLI/API relevantes; se uma rota antiga precisar mudar, mantenha compatibilidade ou migração segura. Não descarte estado persistido sem migração testada.
4. Garanta que permissões e estados de acesso sejam aplicados na navegação e no destino. Ocultar um link não substitui autorização. Preserve os controles existentes e evite conceder acesso implícito.
5. Torne áreas não funcionais indisponíveis de forma honesta e útil, conforme as decisões aprovadas; não mascare falhas com telas decorativas ou dados simulados. Adie o tratamento funcional amplo ao Dia 4.
6. Não altere orquestração, compatibilidade com CLIs, KEV-4B, modelos, integrações ou módulos. Faça mudanças focadas e execute os testes/verificações pertinentes já definidos pelo repositório.

## Critérios de aceitação

- As cinco áreas estão acessíveis e a navegação identifica claramente a localização atual.
- As páginas aprovadas estão sob o grupo correto sem duplicar entradas desnecessárias.
- Rotas antigas/deep links e permissões continuam corretos ou têm migração compatível comprovada.
- UI permanece utilizável nos tamanhos e estados suportados pelo projeto; áreas indisponíveis não alegam sucesso.
- Verificações relevantes passam; qualquer falha preexistente ou bloqueio é reportado com evidência.

## Entrega e handoff

Liste arquivos alterados, rotas migradas e como compatibilidade foi preservada, testes/verificações e resultados, riscos e bloqueios. Deixe ao Dia 4 um inventário atualizado do que ainda não funciona de ponta a ponta.


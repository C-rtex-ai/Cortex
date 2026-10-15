# ADR 0014 — Skills globais: pastas com manifesto, aprovação explícita e entrega por referência

- **Status:** aceito (Sessão 10)
- **Data:** 2026-10-15
- **Contexto:** a S10 (TODO 10.1–10.5; Plan §41) cria as skills: instruções versionadas e reutilizáveis que orientam os Agents, com origem, versão e escopo explícitos, compartilhadas entre Projects e Agents sem copiar conteúdo e sem conceder permissão. Ficam de fora: marketplace e instalação remota, execução de código de skill, Context Manager (S20), skills por Task, fixar versão por Project (o Plan §41.4 cita como possibilidade) e a CLI de gerência (S13).

## Decisões (confirmadas com o usuário)

1. **Formato e lugar.** Uma skill é uma pasta com `skill.json` (manifesto do Cortex) e o conteúdo em Markdown (`SKILL.md` por padrão). As globais ficam em `<data dir>/skills/<pasta>/` e as de projeto em `<raiz do projeto>/.cortex/skills/<pasta>/`. Todas são descobertas por varredura a cada uso. Não há dependência nova, e o manifesto é JSON estrito: um campo desconhecido é recusado.
2. **Conflito.** Mesmo nome em escopos distintos: é entregue a do escopo mais específico, e o conflito aparece como sobreposição explícita (`override`). Mesmo nome e mesmo escopo, de origens distintas: nenhuma é entregue até o usuário desabilitar uma (`ambiguous`). Nunca vale "a última carregada".
3. **Entrega.** Nova capability `skills`. O adapter recebe as referências das skills ativas (nome, versão, descrição e caminho do conteúdo) e as entrega pelas instruções do CLI:
   - Claude Code: `--append-system-prompt <índice>`, nos modos structured e terminal;
   - Codex: `-c developer_instructions=<índice>`;
   - OpenCode: `instructions` (caminhos) em `OPENCODE_CONFIG_CONTENT`.
4. **Superfícies.** O desktop ganha a tela Skills: habilitar, desabilitar, conflitos, pastas inválidas e o conjunto efetivo por Agent. O MCP ganha a tool `list_skills`, somente leitura. Habilitar e desabilitar acontecem só pelo desktop.

## Modelo

- **Identidade e origem.** `skill_id` é `global/<pasta>` ou `project/<project_id>/<pasta>`. A pasta é a identidade, então duas pastas nunca colidem; o que pode conflitar é o `name` do manifesto.
- **Manifesto** (`SkillManifest`, validado em `SkillDefinition::new`):

  | Campo | Regra |
  | --- | --- |
  | `name` | slug, até 64 caracteres |
  | `version` | `MAJOR.MINOR.PATCH`, com `-pre-release` opcional |
  | `description` | uma linha de até 300 caracteres, sem controle, sem direção de texto e sem outro espaço em branco além do espaço (U+2028/U+2029 são recusados) |
  | `scope` | `"global"`, `"project"`, `{"runtime": id}` ou `{"agent": id}` |
  | `content` | nome de arquivo simples, `[A-Za-z0-9._-]`, sem começar por `.` |
  | `runtimes` | para quais runtimes a skill foi escrita; vazio vale para todos |

  `global` e `runtime` só valem na pasta global, `project` só na do projeto, e `agent` nas duas. Um campo como `permissions` ou `allowed_tools` torna o manifesto inválido.
- **Leitura** (`FileSkillSource`, infraestrutura). Cada subpasta é uma skill. Pasta ausente não tem skills.
  - **Conteúdo da pasta.** A pasta de uma skill contém só arquivos regulares: até 32 arquivos e 1 MiB no total, com manifesto de até 64 KiB e conteúdo de até 256 KiB em UTF-8. O BOM é aceito no manifesto.
  - **Links e subpastas.** Uma subpasta ou um link dentro da pasta torna a skill inválida. Uma pasta de skill que é um link é reportada. `.cortex`, `.cortex/skills` e `<data dir>/skills` também são reportados quando são links, e nada abaixo deles é lido.
  - **Limite e falhas.** Cada pasta de skills lê no máximo 256 entradas e reporta as restantes. Uma pasta que não é skill válida vira `InvalidSkill` com o motivo e nunca derruba o catálogo.
- **Fingerprint.** É o SHA-256 de **todos** os arquivos da pasta (nome, tamanho e conteúdo, em ordem). Por isso, qualquer arquivo novo ou editado depois da aprovação deixa a skill `changed`.
- **Aprovação** (`SkillApproval`, registro `skills`, `schema_version` 1). Guarda `enabled`, a `version` e o `fingerprint` aprovados, e `changed_at`.
  - Skill sem registro está desabilitada.
  - Habilitar exige o fingerprint que o usuário viu na lista (`SkillDecision::Enable { fingerprint }`). Se a pasta mudou depois da listagem, o pedido é recusado com `skill.changed_since_listed`, e a atualização é sempre explícita (Plan §41.4–41.5).
  - Desabilitar mantém o registro e não toca a pasta. Desabilitar uma skill nunca habilitada não faz nada.
  - Fingerprint diferente do aprovado deixa a skill `changed`: ela não é entregue até ser aprovada de novo, ou pode ser desabilitada sem aprovar.
- **Precedência:** global < runtime < project < agent. O Plan cita global → projeto → agente; a skill de runtime (adaptação a um CLI) fica entre a global e a do projeto.

## Conjunto efetivo

`resolve` (domínio, puro e determinístico, independente da ordem de leitura) dá, para um Agent, toda skill que se aplica a ele com um status:

| Status | Quando |
| --- | --- |
| `delivered` | habilitada, aprovada, compatível e vencedora do seu nome |
| `disabled` / `changed` | não habilitada / arquivos mudaram desde a aprovação |
| `incompatible_runtime` | `runtimes` não inclui o runtime do Agent |
| `overridden` | outra skill com o mesmo nome e escopo mais específico venceu (lista quais) |
| `ambiguous` | outra skill com o mesmo nome e o mesmo escopo, vinda de outra pasta; nenhuma é entregue (lista quais) |
| `over_limit` | passa de 32 entregues ou de 12 000 caracteres de índice (`MAX_INDEX_CHARS`), contados em ordem de nome |
| `runtime_unsupported` | seria entregue, mas o runtime não declara `skills` |

Se o escopo mais específico de um nome está ambíguo, os menos específicos ficam `overridden` por ele: o nome inteiro espera a decisão do usuário. Os conflitos mostrados ao usuário são derivados dos conjuntos efetivos dos Agents existentes, junto com os Agents afetados. Assim, só há conflito onde duas skills de fato se encontram.

## Fluxo

1. **Início da sessão** (`start_session`, fora de qualquer lock). O Core lê as skills globais e as do Project do Agent, lê as aprovações e resolve o conjunto efetivo. As referências entregues vão em `RuntimeStartRequest::skills`, que fica vazio para um runtime sem `skills`. O log registra `skills.resolved`: nomes@versões entregues e quantas não foram. Um restart resolve de novo. Uma sessão em andamento mantém o conjunto com que começou: no Claude Code e no OpenCode isso vale para o processo inteiro, e no Codex cada turno reusa os argumentos do início. A tela avisa que as mudanças valem quando um agente inicia.
2. **Habilitar/desabilitar** (`set_skill_enabled`, desktop, `Write`). As pastas são relidas.
   - Os erros possíveis são `skill.changed_since_listed`, `skill.invalid_manifest` e `skill.not_found`.
   - Uma decisão igual à já registrada não grava nada nem publica evento.
   - Uma mudança grava o registro e publica `skill.changed`, com `skill_id`, `name`, `version`, `scope` e `enabled`.
3. **Consulta** (`list_skills`, `Read`; Agents podem ler). Devolve as skills com estado, as pastas inválidas, os conflitos e, com `agent_id`, o conjunto efetivo daquele Agent.

## Entrega e permissões

- **Índice.** O índice (`skill_index`, domínio) é igual para Claude Code e Codex. Tem um cabeçalho dizendo que skill só orienta e não concede permissão, e uma linha por skill com nome, versão, descrição e caminho do arquivo. O agente lê o arquivo quando o trabalho corresponde à descrição; o Cortex nunca copia o conteúdo. O orçamento de 12 000 caracteres mantém a linha de comando abaixo do limite do Windows mesmo depois do escape TOML do Codex.
- **Claude Code.** O CLI recusa ler fora da raiz do Project sem aprovação: verificado no 2.1.296, `Read` é negado com `--permission-prompts none`.
  - Por isso, cada pasta de skill entregue vira `--add-dir <pasta>` e fica legível. Editar continua exigindo uma aprovação que a sessão estruturada não pode dar (verificado: `Edit` negado).
  - No modo terminal, a edição seria perguntada ao usuário pelo próprio CLI, como para o Project.
  - Como o fingerprint cobre todos os arquivos da pasta, o que fica legível é exatamente o que foi aprovado. É o único acesso que uma skill acrescenta.
- **Codex.** Recebe `-c developer_instructions=<índice>` (string TOML) antes de `resume`, em todo turno. O sandbox continua `read-only`, que já lê o disco. A opção substitui, naquela execução, um `developer_instructions` da config do usuário.
- **OpenCode.** Recebe `OPENCODE_CONFIG_CONTENT` com os caminhos em `instructions`, e o próprio OpenCode lê os arquivos.
  - Um `OPENCODE_CONFIG_CONTENT` herdado do ambiente do Cortex é preservado: os caminhos são acrescentados ao seu `instructions`. Um valor herdado que não é objeto JSON é deixado como está, e a sessão fica sem skills.
  - Se a própria requisição traz essa variável, nada é acrescentado.
  - `OPENCODE_PERMISSION` continua como antes.
- **Contrato.** O contrato de runtime não mudou de versão: a capability e o campo são aditivos, e um adapter que não declara `skills` não recebe nenhuma.

## Superfícies

- **Desktop:** o item Skills da sidebar está habilitado.
  - A tabela mostra nome, escopo, versão, origem, estado e ações: Enable, Disable, ou, numa skill `changed`, Approve e Disable.
  - A tela também lista as pastas inválidas com o motivo, os conflitos e o conjunto efetivo de um Agent escolhido, com o motivo de cada exclusão. Rescan relê as pastas.
  - O host tem os comandos `list_skills` e `set_skill_enabled`. Este último recebe o fingerprint mostrado para habilitar, e nenhum para desabilitar.
- **MCP:** `list_skills` (`agent_id` opcional), somente leitura, documentada em `docs/reference.md` junto com a tela.

## Validação

- **Rust.** Foram executados `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, os testes de todo o workspace e `cargo test -p cortex-desktop`, todos limpos:

  | Crate | Testes |
  | --- | --- |
  | domínio | 154 |
  | aplicação | 165 |
  | infraestrutura | 87 + 32 de integração |
  | MCP | 68 |
  | Claude Code | 37 |
  | Codex | 37 |
  | OpenCode | 43 |
  | composition root | 77 em 11 suítes, incluindo `skills` |
  | desktop | 35 |

  Ficou de fora o teste de integração `codex` do composition root, que o antivírus deste ambiente bloqueia, como nas sessões anteriores.
- **Frontend.** Vitest com 387 testes em 22 arquivos, `tsc` e `npm run build` limpos; o site de documentação passa em `build` e `check`.
- **Testes novos.** Cobrem:
  - manifesto inválido, campo de permissão e separadores de linha;
  - precedência, conflito explícito, ambiguidade e determinismo;
  - os limites de 32 skills e do índice;
  - aprovação de todos os arquivos, subpasta e links (com junction NTFS real);
  - persistência com `schema_version` e `skill.changed` uma vez por decisão;
  - fingerprint obsoleto recusado;
  - skill desabilitada e skill `changed` que não chegam ao adapter;
  - ambiente e flags de permissão iguais com e sem skills;
  - a mescla da config do OpenCode;
  - ponta a ponta no composition root com MCP real e restart.
- **E2E na app real.** A app rodou com um diretório de dados isolado, uma skill global e uma de projeto:
  - as duas foram habilitadas pela tela;
  - o conjunto efetivo dos três runtimes saiu `delivered`;
  - num turno real, Claude Code (haiku) e Codex leram os dois arquivos e responderam os tokens deles, e o OpenCode (`opencode/big-pickle`) respondeu os dois tokens a partir das suas `instructions`;
  - depois de desabilitar a global pela tela, Claude e OpenCode reiniciados receberam só a de projeto;
  - um fingerprint obsoleto foi recusado pelo comando do host;
  - o log não contém conteúdo de skill nem credencial;
  - o fechamento terminou sem processo órfão.

## Limitações

- O conteúdo é conferido no início da sessão, mas o runtime o lê depois. Uma edição feita entre os dois momentos chega sem nova aprovação, só até o próximo início: a skill aparece como `changed` na tela, e a próxima sessão já a retém. No Codex isso vale para cada turno da sessão em andamento.
- Fixar versão por Project, fontes remotas com verificação de origem e skills por Task ficam para depois (Plan §41.4, §66).
- Uma pasta de skill não pode ter subpastas (por exemplo `scripts/` ou `references/` do formato Agent Skills). Isso pode ser revisto quando o fingerprint e a entrega cobrirem árvores.

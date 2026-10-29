# apps/desktop/ui/src/components/OrchestratorPanel.tsx

- titleOf · function · L24-L27 — function titleOf(text: string): string
- OrchestratorStatus · function · L30-L43 — function OrchestratorStatus()
- TaskEntry · function · L45-L79 — function TaskEntry({ objective, task }: { objective: ObjectiveDto; task: TaskDto })
- ConversationHistory · function · L82-L120 — function ConversationHistory({ conversations, objectives, currentId, onOpen, }: { conversations: ConversationDto[] | null; objectives: ObjectiveDto[] | null; currentId: string | null; onOpen: (conversationId: string) => void; })
- OrchestratorPanel · function · L127-L300 — function OrchestratorPanel({ draft, setDraft }: { draft: string; setDraft: (draft: string) => void })
- send · function · L174-L192 — send = async ()
- startNew · function · L195-L204 — startNew = async ()
- open · function · L206-L209 — open = (conversationId: string)
- cancel · function · L211-L218 — cancel = async (objective: ObjectiveDto)

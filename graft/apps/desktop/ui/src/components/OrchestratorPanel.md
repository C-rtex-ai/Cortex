# apps/desktop/ui/src/components/OrchestratorPanel.tsx

- titleOf · function · L24-L27 — function titleOf(text: string): string
- pauseLine · function · L30-L39 — function pauseLine(objective: ObjectiveDto): string
- OrchestratorStatus · function · L42-L55 — function OrchestratorStatus()
- TaskEntry · function · L57-L91 — function TaskEntry({ objective, task }: { objective: ObjectiveDto; task: TaskDto })
- ConversationHistory · function · L94-L132 — function ConversationHistory({ conversations, objectives, currentId, onOpen, }: { conversations: ConversationDto[] | null; objectives: ObjectiveDto[] | null; currentId: string | null; onOpen: (conversationId: string) => void; })
- OrchestratorPanel · function · L139-L353 — function OrchestratorPanel({ draft, setDraft }: { draft: string; setDraft: (draft: string) => void })
- send · function · L188-L206 — send = async ()
- startNew · function · L209-L218 — startNew = async ()
- open · function · L220-L223 — open = (conversationId: string)
- decide · function · L226-L233 — decide = async (action: () => Promise<void>)

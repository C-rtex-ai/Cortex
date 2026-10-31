# apps/desktop/ui/src/components/OrchestratorPanel.tsx

- titleOf · function · L25-L28 — function titleOf(text: string): string
- pauseLine · function · L31-L40 — function pauseLine(objective: ObjectiveDto): string
- OrchestratorStatus · function · L43-L56 — function OrchestratorStatus()
- TaskEntry · function · L58-L92 — function TaskEntry({ objective, task }: { objective: ObjectiveDto; task: TaskDto })
- ConversationHistory · function · L95-L133 — function ConversationHistory({ conversations, objectives, currentId, onOpen, }: { conversations: ConversationDto[] | null; objectives: ObjectiveDto[] | null; currentId: string | null; onOpen: (conversationId: string) => void; })
- OrchestratorPanel · function · L140-L355 — function OrchestratorPanel({ draft, setDraft }: { draft: string; setDraft: (draft: string) => void })
- send · function · L189-L207 — send = async ()
- startNew · function · L210-L219 — startNew = async ()
- open · function · L221-L224 — open = (conversationId: string)
- decide · function · L227-L234 — decide = async (action: () => Promise<void>)

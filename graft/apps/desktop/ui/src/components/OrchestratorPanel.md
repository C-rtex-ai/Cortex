# apps/desktop/ui/src/components/OrchestratorPanel.tsx

- titleOf · function · L25-L28 — function titleOf(text: string): string
- pauseLine · function · L31-L40 — function pauseLine(objective: ObjectiveDto): string
- OrchestratorStatus · function · L43-L56 — function OrchestratorStatus()
- TaskEntry · function · L58-L95 — function TaskEntry({ objective, task }: { objective: ObjectiveDto; task: TaskDto })
- ConversationHistory · function · L98-L136 — function ConversationHistory({ conversations, objectives, currentId, onOpen, }: { conversations: ConversationDto[] | null; objectives: ObjectiveDto[] | null; currentId: string | null; onOpen: (conversationId: string) => void; })
- OrchestratorPanel · function · L143-L357 — function OrchestratorPanel({ draft, setDraft }: { draft: string; setDraft: (draft: string) => void })
- send · function · L192-L210 — send = async ()
- startNew · function · L213-L222 — startNew = async ()
- open · function · L224-L227 — open = (conversationId: string)
- decide · function · L230-L237 — decide = async (action: () => Promise<void>)

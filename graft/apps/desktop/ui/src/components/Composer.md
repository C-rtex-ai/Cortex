# apps/desktop/ui/src/components/Composer.tsx

- MentionableAgent · type · L24-L24 — type MentionableAgent = Pick<AgentDto, "agent_id" | "display_name" | "runtime_id">;
- ComposerProps · interface · L26-L55 — interface ComposerProps
- MenuItem · interface · L58-L65 — interface MenuItem
- Composer · function · L76-L363 — function Composer({ context, destination, label, placeholder, value, onChange, onSubmit, inputDisabled, inputTitle, sendDisabled, sendTitle, commands, onCommandsOpen, agents, references = [], onReferencesChange, findReferences, voice, }: ComposerProps)
- replaceToken · function · L119-L133 — replaceToken = (insert: string)
- onKeyDown · function · L196-L220 — onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>)

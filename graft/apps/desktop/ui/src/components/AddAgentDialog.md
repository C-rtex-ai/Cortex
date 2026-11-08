# apps/desktop/ui/src/components/AddAgentDialog.tsx

- FieldControlProps · interface · L31-L35 — interface FieldControlProps
- Field · function · L37-L68 — function Field({ label, hint, error, children, }: { label: string; hint?: string; error?: string; children: (control: FieldControlProps) => ReactNode; })
- useModalFocus · function · L71-L87 — function useModalFocus(initial: RefObject<HTMLElement | null>, busy: boolean, onClose: () => void)
- closeOnEscape · function · L81-L83 — closeOnEscape = (event: globalThis.KeyboardEvent)
- trapFocus · function · L90-L105 — function trapFocus(event: KeyboardEvent<HTMLFormElement>)
- AddAgentDialog · function · L107-L419 — function AddAgentDialog({ onClose, initialRuntimeId = DEFAULT_RUNTIME_ID }: { onClose: () => void; initialRuntimeId?: string })
- submit · function · L177-L222 — submit = async (event: FormEvent)
- chooseRuntime · function · L224-L228 — chooseRuntime = (id: string)

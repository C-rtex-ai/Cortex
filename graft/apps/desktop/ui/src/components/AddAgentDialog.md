# apps/desktop/ui/src/components/AddAgentDialog.tsx

- FieldControlProps · interface · L41-L45 — interface FieldControlProps
- Field · function · L47-L78 — function Field({ label, hint, error, children, }: { label: string; hint?: string; error?: string; children: (control: FieldControlProps) => ReactNode; })
- useModalFocus · function · L81-L97 — function useModalFocus(initial: RefObject<HTMLElement | null>, busy: boolean, onClose: () => void)
- closeOnEscape · function · L91-L93 — closeOnEscape = (event: globalThis.KeyboardEvent)
- trapFocus · function · L100-L115 — function trapFocus(event: KeyboardEvent<HTMLFormElement>)
- AddAgentDialog · function · L117-L458 — function AddAgentDialog({ onClose, initialRuntimeId = DEFAULT_RUNTIME_ID }: { onClose: () => void; initialRuntimeId?: string })
- submit · function · L191-L236 — submit = async (event: FormEvent)
- chooseRuntime · function · L238-L244 — chooseRuntime = (id: string)

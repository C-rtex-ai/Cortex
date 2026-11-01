# apps/desktop/ui/src/components/AddAgentDialog.tsx

- FieldControlProps · interface · L31-L35 — interface FieldControlProps
- Field · function · L37-L68 — function Field({ label, hint, error, children, }: { label: string; hint?: string; error?: string; children: (control: FieldControlProps) => ReactNode; })
- useModalFocus · function · L71-L87 — function useModalFocus(initial: RefObject<HTMLElement | null>, busy: boolean, onClose: () => void)
- closeOnEscape · function · L81-L83 — closeOnEscape = (event: globalThis.KeyboardEvent)
- trapFocus · function · L90-L105 — function trapFocus(event: KeyboardEvent<HTMLFormElement>)
- AddAgentDialog · function · L107-L399 — function AddAgentDialog({ onClose }: { onClose: () => void })
- submit · function · L174-L219 — submit = async (event: FormEvent)
- chooseRuntime · function · L221-L225 — chooseRuntime = (id: string)

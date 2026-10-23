# apps/desktop/ui/src/components/AddAgentDialog.tsx

- FieldControlProps · interface · L28-L32 — interface FieldControlProps
- Field · function · L34-L65 — function Field({ label, hint, error, children, }: { label: string; hint?: string; error?: string; children: (control: FieldControlProps) => ReactNode; })
- useModalFocus · function · L68-L84 — function useModalFocus(initial: RefObject<HTMLElement | null>, busy: boolean, onClose: () => void)
- closeOnEscape · function · L78-L80 — closeOnEscape = (event: globalThis.KeyboardEvent)
- trapFocus · function · L87-L102 — function trapFocus(event: KeyboardEvent<HTMLFormElement>)
- AddAgentDialog · function · L104-L375 — function AddAgentDialog({ onClose }: { onClose: () => void })
- submit · function · L161-L204 — submit = async (event: FormEvent)
- chooseRuntime · function · L207-L214 — chooseRuntime = (id: string)

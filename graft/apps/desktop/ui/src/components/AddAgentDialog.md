# apps/desktop/ui/src/components/AddAgentDialog.tsx

- FieldControlProps · interface · L30-L34 — interface FieldControlProps
- Field · function · L36-L67 — function Field({ label, hint, error, children, }: { label: string; hint?: string; error?: string; children: (control: FieldControlProps) => ReactNode; })
- useModalFocus · function · L70-L86 — function useModalFocus(initial: RefObject<HTMLElement | null>, busy: boolean, onClose: () => void)
- closeOnEscape · function · L80-L82 — closeOnEscape = (event: globalThis.KeyboardEvent)
- trapFocus · function · L89-L104 — function trapFocus(event: KeyboardEvent<HTMLFormElement>)
- AddAgentDialog · function · L106-L377 — function AddAgentDialog({ onClose }: { onClose: () => void })
- submit · function · L165-L208 — submit = async (event: FormEvent)
- chooseRuntime · function · L210-L214 — chooseRuntime = (id: string)

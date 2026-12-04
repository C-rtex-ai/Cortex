# apps/desktop/ui/src/test/sidebar.test.tsx

- Props · type · L19-L19 — type Props = Partial<ComponentProps<typeof Sidebar>>;
- renderSidebar · function · L21-L24 — function renderSidebar({ page = "workspace/agents", onNavigate = vi.fn(), ...props }: Props = {})
- Collapsible · function · L27-L38 — function Collapsible({ onNavigate = () => {} }: { onNavigate?: (page: PageId) => void })
- nav · function · L40-L40 — nav = ()
- header · function · L41-L41 — header = (name: string)
- pagesOf · function · L42-L42 — pagesOf = (name: string)
- names · function · L43-L43 — names = (buttons: HTMLElement[])
- toggle · function · L197-L197 — toggle = (target: Element | Window = window)
- trigger · function · L211-L211 — trigger = ()
- trigger · function · L320-L320 — trigger = ()
- items · function · L321-L324 — items = ()

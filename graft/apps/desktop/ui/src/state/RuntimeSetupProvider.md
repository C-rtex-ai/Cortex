# apps/desktop/ui/src/state/RuntimeSetupProvider.tsx

- SetupCommand · type · L20-L20 — type SetupCommand = "check" | "install" | "cancel" | "finish";
- RuntimeSetupApi · interface · L22-L47 — interface RuntimeSetupApi
- useRuntimeSetup · function · L51-L55 — function useRuntimeSetup(): RuntimeSetupApi
- anyChecking · function · L57-L59 — function anyChecking(setup: RuntimeSetupDto | null): boolean
- RuntimeSetupProvider · function · L67-L216 — function RuntimeSetupProvider({ client, children }: { client: CortexClient; children: ReactNode })
- onVisible · function · L155-L157 — onVisible = ()

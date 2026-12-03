import { useEffect, useId, useState, type ReactNode } from "react";
import { Bell, Brain, Cpu, LayoutGrid, Palette, ShieldAlert, Wand2, type LucideIcon } from "lucide-react";

import { toErrorDto } from "../api/errors";
import type { CoreStatusDto, ErrorDto } from "../api/types";
import { CARD_HEIGHT, CARD_WIDTH, DEFAULT_CARD_SIZE, cardSizeOf, readCardSize, type CardSize } from "../cardSize";
import { THEMES, THEME_EVENT, applyTheme, storedTheme } from "../theme";
import { preferencesUpdate, useSettings } from "../state/SettingsProvider";
import { MY_ACCOUNT_ID } from "./AccountMenu";
import { AccountSection } from "./AccountSection";
import { Button } from "./Button";
import { Details, Fact } from "./Details";
import { ConfirmDialog } from "./ConfirmDialog";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./SettingsView.module.css";
import { ThemePreview } from "./ThemeDialog";

const ROUTER_STATES: Record<string, string> = {
  not_configured: "Not configured",
  starting: "Starting",
  ready: "Ready",
  unavailable: "Unavailable",
};

/** How long "Saved" stays after a save. */
const SAVED_NOTE_MS = 2500;

function sameSize(a: CardSize, b: CardSize): boolean {
  return a.width === b.width && a.height === b.height;
}

/** One card of settings, titled, with the symbol of what it is about. */
function Section({
  title,
  icon: Icon,
  anchor,
  shown = true,
  children,
}: {
  title: string;
  icon: LucideIcon;
  anchor?: string;
  /** Whether the section belongs to the page on screen. */
  shown?: boolean;
  children: ReactNode;
}) {
  const id = useId();
  if (!shown) return null;
  return (
    // An anchored section can take the focus, for the links that open Settings at it.
    <section id={anchor} tabIndex={anchor ? -1 : undefined} className={styles.section} aria-labelledby={id}>
      <header className={styles.sectionHead}>
        <span className={styles.tile} aria-hidden="true">
          <Icon size={15} strokeWidth={1.9} />
        </span>
        <h2 id={id} className={styles.title}>
          {title}
        </h2>
      </header>
      <div className={styles.sectionBody}>{children}</div>
    </section>
  );
}

/** A setting that is on or off: its name and what it does, and the switch at the right. */
export function SwitchRow({
  label,
  hint,
  checked,
  disabled,
  onChange,
}: {
  label: string;
  hint?: ReactNode;
  checked: boolean;
  disabled?: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <label className={styles.switchRow}>
      <span className={styles.rowText}>
        <span className={styles.rowLabel}>{label}</span>
        {hint ? <span className={styles.rowHint}>{hint}</span> : null}
      </span>
      <input
        type="checkbox"
        className={styles.switch}
        checked={checked}
        disabled={disabled}
        onChange={(event) => onChange(event.target.checked)}
      />
    </label>
  );
}

/** Which part of the settings is on screen: one page of the Settings window, or the rules shown in Control. */
export type SettingsPage = "general" | "permissions" | "models" | "account";

/**
 * The settings (S13.1, ADR 0030, WIT-61). The Core's settings (Automatic Decisions, the Default Model) and the user's
 * preferences apply as soon as they are saved. Permissions and Models both save through `saveSettings`, each passing
 * the current value of the other half.
 */
export function SettingsView({ page }: { core?: CoreStatusDto; page: SettingsPage }) {
  const { settings, preferences, error, saveSettings, savePreferences, yolo, setYolo } = useSettings();
  const [failure, setFailure] = useState<ErrorDto | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirmingYolo, setConfirmingYolo] = useState(false);
  const [theme, setTheme] = useState(storedTheme);
  const modelId = useId();
  const cardWidthId = useId();
  const cardHeightId = useId();
  const [cardWidth, setCardWidth] = useState("");
  const [cardHeight, setCardHeight] = useState("");
  /** A save just went through (QUAL-005); cleared after a moment. */
  const [saved, setSaved] = useState(false);
  const savedCard = cardSizeOf(preferences);
  const typedCard = readCardSize(cardWidth, cardHeight);

  useEffect(() => {
    if (!saved) return;
    const timer = setTimeout(() => setSaved(false), SAVED_NOTE_MS);
    return () => clearTimeout(timer);
  }, [saved]);

  useEffect(() => {
    const follow = () => setTheme(storedTheme());
    window.addEventListener(THEME_EVENT, follow);
    return () => window.removeEventListener(THEME_EVENT, follow);
  }, []);

  useEffect(() => {
    setCardWidth(String(savedCard.width));
    setCardHeight(String(savedCard.height));
  }, [savedCard.width, savedCard.height]);

  /** Runs a change; says "Saved" once it went through. */
  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    setFailure(null);
    setSaved(false);
    try {
      await action();
      setSaved(true);
    } catch (reason) {
      setFailure(toErrorDto(reason));
    } finally {
      setBusy(false);
    }
  };

  const saveCardSize = (size: CardSize) => {
    if (!preferences) return;
    void run(() =>
      savePreferences(preferencesUpdate(preferences, { card_width: size.width, card_height: size.height })),
    );
  };

  // The pages that read the Core's settings say when they could not be read.
  const problem = settings?.problem ? (
    <>
      <p className={styles.warning} role="status">
        The saved settings could not be read, so Cortex is using the defaults.
      </p>
      <Details>
        <Fact label="Problem">{settings.problem}</Fact>
      </Details>
    </>
  ) : null;

  const loading = (
    <p className={styles.hint} data-loading>
      Loading…
    </p>
  );

  return (
    <div className={`${styles.area} ${page === "permissions" ? styles.inline : ""}`}>
      {failure ? <ErrorNotice error={failure} onDismiss={() => setFailure(null)} /> : null}
      {error ? <ErrorNotice error={error} /> : null}
      <p className={`${styles.saved} ${saved ? styles.savedOn : ""}`} role="status">
        {saved ? "Saved" : ""}
      </p>

      {page === "account" ? (
        <Section title="My Account" icon={Brain} anchor={MY_ACCOUNT_ID}>
          <AccountSection />
        </Section>
      ) : null}

      <Section title="Automatic Decisions" icon={Wand2} shown={page === "permissions"}>
        {settings ? (
          <>
            <SwitchRow
              label="Let Cortex pick the model for each task"
              hint="Safe requests (reading and editing inside the project) are always allowed; risky ones ask you."
              checked={settings.automatic_decisions}
              disabled={busy}
              onChange={(checked) => void run(() => saveSettings(checked, settings.default_model))}
            />
            {problem}
          </>
        ) : (
          loading
        )}
      </Section>

      <Section title="YOLO mode" icon={ShieldAlert} shown={page === "permissions"}>
        <SwitchRow
          label="Allow every command without asking"
          hint="Dangerous: agents run, change and delete anything with no question. Off again when Cortex restarts."
          checked={yolo}
          disabled={busy}
          onChange={(checked) => {
            // Turning it on asks first; turning it off is always safe.
            if (checked) setConfirmingYolo(true);
            else void run(() => setYolo(false));
          }}
        />
        {confirmingYolo ? (
          <ConfirmDialog
            title="Turn on YOLO mode?"
            confirmLabel="Turn on YOLO"
            busyLabel="Turning on…"
            destructive
            onConfirm={() => run(() => setYolo(true))}
            onClose={() => setConfirmingYolo(false)}
          >
            <p>
              Every permission request of every agent will be allowed at once: shell commands, edits and deletions
              inside and outside the project, and web access. A wrong instruction can destroy files or leak data.
            </p>
            <p>It stays on until you turn it off or restart Cortex.</p>
          </ConfirmDialog>
        ) : null}
      </Section>

      <Section title="Model router" icon={Cpu} shown={page === "models"}>
        {settings ? (
          <>
            <div className={styles.statusLine}>
              <span className={styles.statusDot} data-state={settings.router.state} aria-hidden="true" />
              <span className={styles.value}>{settings.router.name ?? "No router"}</span>
              <span className={styles.hint}>{ROUTER_STATES[settings.router.state] ?? settings.router.state}</span>
            </div>
            {settings.router.detail ? (
              <Details>
                <Fact label="Router">{settings.router.detail}</Fact>
              </Details>
            ) : null}
            <p className={styles.hint}>
              Picks the model of each task while Automatic Decisions is {settings.automatic_decisions ? "on" : "off"}{" "}
              (in Control).
            </p>
            {problem}
          </>
        ) : (
          loading
        )}
      </Section>

      <Section title="Default Model" icon={Brain} shown={page === "models"}>
        {settings ? (
          settings.models.length > 0 ? (
            <>
              <label className={styles.field} htmlFor={modelId}>
                <span className={styles.label}>Model</span>
                <select
                  id={modelId}
                  className={styles.input}
                  value={settings.default_model}
                  disabled={busy}
                  onChange={(event) =>
                    void run(() => saveSettings(settings.automatic_decisions, event.target.value))
                  }
                >
                  {settings.models.map((model) => (
                    <option key={model} value={model}>
                      {model}
                    </option>
                  ))}
                </select>
              </label>
              <p className={styles.hint}>Used when no task names a model and the router cannot decide.</p>
            </>
          ) : (
            <p className={styles.hint}>No runtime can switch models, so there is nothing to choose.</p>
          )
        ) : (
          loading
        )}
      </Section>

      <Section title="Appearance" icon={Palette} shown={page === "general"}>
        <div className={styles.themes} role="radiogroup" aria-label="Theme">
          {THEMES.map((option) => (
            <button
              key={option.id}
              type="button"
              role="radio"
              aria-checked={option.id === theme}
              className={`${styles.theme} ${option.id === theme ? styles.themeOn : ""}`}
              onClick={() => {
                applyTheme(option.id);
                setTheme(option.id);
              }}
            >
              <ThemePreview theme={option.id} />
              <span className={styles.themeName}>{option.name.replace(/^Cortex /, "")}</span>
            </button>
          ))}
        </div>
      </Section>

      <Section title="Agent card size" icon={LayoutGrid} shown={page === "general"}>
        {preferences ? (
          <>
            <div className={styles.pair}>
              <label className={styles.field} htmlFor={cardWidthId}>
                <span className={styles.label}>Width</span>
                <input
                  id={cardWidthId}
                  type="number"
                  className={`${styles.input} ${styles.mono}`}
                  min={CARD_WIDTH.min}
                  max={CARD_WIDTH.max}
                  value={cardWidth}
                  onChange={(event) => setCardWidth(event.target.value)}
                />
              </label>
              <label className={styles.field} htmlFor={cardHeightId}>
                <span className={styles.label}>Height</span>
                <input
                  id={cardHeightId}
                  type="number"
                  className={`${styles.input} ${styles.mono}`}
                  min={CARD_HEIGHT.min}
                  max={CARD_HEIGHT.max}
                  value={cardHeight}
                  onChange={(event) => setCardHeight(event.target.value)}
                />
              </label>
              <div className={styles.actions}>
                <Button
                  variant="primary"
                  disabled={busy || typedCard === null || sameSize(typedCard, savedCard)}
                  onClick={() => typedCard && saveCardSize(typedCard)}
                >
                  Save
                </Button>
                {sameSize(savedCard, DEFAULT_CARD_SIZE) ? null : (
                  <Button disabled={busy} onClick={() => saveCardSize(DEFAULT_CARD_SIZE)}>
                    Use the default
                  </Button>
                )}
              </div>
            </div>
            {typedCard === null ? (
              <p className={styles.warning} role="alert">
                Use a width from {CARD_WIDTH.min} to {CARD_WIDTH.max} and a height from {CARD_HEIGHT.min} to{" "}
                {CARD_HEIGHT.max} pixels to save.
              </p>
            ) : null}
          </>
        ) : (
          loading
        )}
      </Section>

      <Section title="Notifications" icon={Bell} shown={page === "general"}>
        {preferences ? (
          (
            [
              ["notify_task_completed", "Task completed"],
              ["notify_task_failed", "Task failed"],
              ["notify_approval_required", "Approval required"],
            ] as const
          ).map(([key, label]) => (
            <SwitchRow
              key={key}
              label={label}
              checked={preferences[key]}
              disabled={busy}
              onChange={(checked) => void run(() => savePreferences(preferencesUpdate(preferences, { [key]: checked })))}
            />
          ))
        ) : (
          loading
        )}
      </Section>
    </div>
  );
}

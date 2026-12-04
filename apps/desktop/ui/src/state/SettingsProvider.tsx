import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";

import type { CortexClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type { ApprovalDto, ErrorDto, PreferencesDto, PreferencesUpdate, SettingsDto } from "../api/types";

/** What can change the approvals (S13.1, ADR 0030). */
const APPROVAL_EVENTS = new Set(["approval.requested", "approval.decided"]);
/** The most in-app notices shown at once; older ones go first. */
const MAX_NOTICES = 4;
/** How often the settings are read again while the router starts: no event says when it is ready. */
export const ROUTER_POLL_MS = 2000;

export type NoticeKind = "task_completed" | "task_failed" | "approval_required";

/** An in-app notice (no OS notification): what happened, and what it is about. */
export interface Notice {
  id: number;
  kind: NoticeKind;
  /** The Task (`task_id`) or the permission request (`approval_id`) it is about. */
  subject: string;
  /** The tool and what it would do, for an approval. */
  detail?: string;
}

interface SettingsApi {
  /** The Core's last answer; `null` until the first one arrives. */
  settings: SettingsDto | null;
  preferences: PreferencesDto | null;
  approvals: ApprovalDto[] | null;
  /** Why the last read failed. */
  error: ErrorDto | null;
  notices: Notice[];
  dismiss(id: number): void;
  /** Saves the Core's settings; rejects with the Core's error and keeps the previous ones. */
  saveSettings(automaticDecisions: boolean, defaultModel: string): Promise<void>;
  /** Saves the per-user preferences; rejects with the error and keeps the previous ones. */
  savePreferences(update: PreferencesUpdate): Promise<void>;
  /** Allows or denies a waiting request, then reads the list again (also when it fails: it may be gone). */
  decide(approvalId: string, allow: boolean): Promise<void>;
  /** YOLO (ADR 0043): every permission request is allowed at once. Off until the Core says otherwise. */
  yolo: boolean;
  /** Turns YOLO on or off; rejects with the Core's error and keeps the state it had. */
  setYolo(enabled: boolean): Promise<void>;
  openLogsFolder(): Promise<void>;
}

const SettingsContext = createContext<SettingsApi | null>(null);

export function useSettings(): SettingsApi {
  const api = useContext(SettingsContext);
  if (!api) throw new Error("useSettings must be used inside <SettingsProvider>");
  return api;
}

/** The preferences as the Core takes them back: every field as it is now, with the patch applied. */
export function preferencesUpdate(preferences: PreferencesDto, patch: Partial<PreferencesUpdate>): PreferencesUpdate {
  return {
    notify_task_completed: preferences.notify_task_completed,
    notify_task_failed: preferences.notify_task_failed,
    notify_approval_required: preferences.notify_approval_required,
    default_workspace: preferences.default_workspace,
    card_width: preferences.card_width,
    card_height: preferences.card_height,
    launch_at_sign_in: preferences.launch_at_sign_in,
    ...patch,
  };
}

/** Which preference lets a notice through. */
function allowed(kind: NoticeKind, preferences: PreferencesDto | null): boolean {
  // Until the preferences are read, the defaults (every notice) apply.
  if (!preferences) return true;
  return kind === "task_completed"
    ? preferences.notify_task_completed
    : kind === "task_failed"
      ? preferences.notify_task_failed
      : preferences.notify_approval_required;
}

/**
 * Keeps the Settings (the Core's and the user's), the permission requests and the in-app notices. Everything is read
 * once when mounted; the approvals again after every `approval.*` event and the settings after `settings.changed`.
 * Task completions and failures and new requests become notices, as the preferences allow.
 */
export function SettingsProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const [settings, setSettings] = useState<SettingsDto | null>(null);
  const [preferences, setPreferences] = useState<PreferencesDto | null>(null);
  const [approvals, setApprovals] = useState<ApprovalDto[] | null>(null);
  const [error, setError] = useState<ErrorDto | null>(null);
  const [yolo, setYoloState] = useState(false);
  const [notices, setNotices] = useState<Notice[]>([]);
  const preferencesRef = useRef<PreferencesDto | null>(null);
  const nextNotice = useRef(1);

  const readApprovals = useCallback(async () => {
    try {
      setApprovals(await client.listApprovals());
    } catch (reason) {
      setError(toErrorDto(reason));
    }
  }, [client]);

  const readSettings = useCallback(async () => {
    try {
      setSettings(await client.getSettings());
    } catch (reason) {
      setError(toErrorDto(reason));
    }
  }, [client]);

  const notify = useCallback((notice: Omit<Notice, "id">) => {
    if (!allowed(notice.kind, preferencesRef.current)) return;
    const id = nextNotice.current++;
    setNotices((held) => [...held, { ...notice, id }].slice(-MAX_NOTICES));
  }, []);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void readSettings();
    void readApprovals();
    client.getYolo().then(
      (on) => {
        if (!disposed) setYoloState(on);
      },
      (reason) => {
        if (!disposed) setError(toErrorDto(reason));
      },
    );
    client.getPreferences().then(
      (read) => {
        preferencesRef.current = read;
        if (!disposed) setPreferences(read);
      },
      (reason) => {
        if (!disposed) setError(toErrorDto(reason));
      },
    );
    client
      .onEvent((event) => {
        const payload = event.payload as Record<string, unknown>;
        if (APPROVAL_EVENTS.has(event.event_type)) void readApprovals();
        if (event.event_type === "settings.changed") void readSettings();
        if (event.event_type === "yolo.changed") setYoloState(payload.enabled === true);
        if (event.event_type === "approval.requested") {
          notify({
            kind: "approval_required",
            subject: String(payload.approval_id ?? ""),
            detail: typeof payload.tool === "string" ? payload.tool : undefined,
          });
        } else if (event.event_type === "task.completed" || event.event_type === "task.failed") {
          notify({
            kind: event.event_type === "task.completed" ? "task_completed" : "task_failed",
            subject: String(payload.task_id ?? ""),
          });
        }
      })
      .then(
        (cancel) => {
          // Under StrictMode the cleanup can run before the subscription resolves.
          if (disposed) cancel();
          else unlisten = cancel;
        },
        (reason) => {
          if (!disposed) setError(toErrorDto(reason));
        },
      );
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [client, notify, readApprovals, readSettings]);

  const routerState = settings?.router.state;
  useEffect(() => {
    if (routerState !== "starting") return;
    const timer = setInterval(() => void readSettings(), ROUTER_POLL_MS);
    return () => clearInterval(timer);
  }, [routerState, readSettings]);

  const saveSettings = useCallback(
    async (automaticDecisions: boolean, defaultModel: string) => {
      setSettings(await client.updateSettings(automaticDecisions, defaultModel));
    },
    [client],
  );

  const savePreferences = useCallback(
    async (update: PreferencesUpdate) => {
      const saved = await client.updatePreferences(update);
      preferencesRef.current = saved;
      setPreferences(saved);
    },
    [client],
  );

  const decide = useCallback(
    async (approvalId: string, allow: boolean) => {
      try {
        await client.decideApproval(approvalId, allow);
      } finally {
        void readApprovals();
      }
    },
    [client, readApprovals],
  );

  const setYolo = useCallback(
    async (enabled: boolean) => {
      try {
        setYoloState(await client.setYolo(enabled));
      } finally {
        // Turning it on allows what waited.
        void readApprovals();
      }
    },
    [client, readApprovals],
  );

  const dismiss = useCallback((id: number) => {
    setNotices((held) => held.filter((notice) => notice.id !== id));
  }, []);

  const openLogsFolder = useCallback(() => client.openLogsFolder(), [client]);

  const api = useMemo<SettingsApi>(
    () => ({
      settings,
      preferences,
      approvals,
      error,
      notices,
      dismiss,
      saveSettings,
      savePreferences,
      decide,
      yolo,
      setYolo,
      openLogsFolder,
    }),
    [
      settings,
      preferences,
      approvals,
      error,
      notices,
      dismiss,
      saveSettings,
      savePreferences,
      decide,
      yolo,
      setYolo,
      openLogsFolder,
    ],
  );
  return <SettingsContext.Provider value={api}>{children}</SettingsContext.Provider>;
}

import { useState } from "react";
import type { ComponentType, CSSProperties } from "react";

import { tauriClient } from "../api/tauriClient";
import { BETA_API } from "../feedback/betaFeedback";
import { EditEmblem, MyCortexEmblem } from "./AppEmblems";
import { Button } from "./Button";
import styles from "./AppsView.module.css";

/** Where an installer comes from: a public link, or a beta installer the beta service signs for this token. */
type Source = { kind: "url"; url: string } | { kind: "beta"; app: string };

interface CortexApp {
  name: string;
  version: string;
  summary: string;
  source: Source;
  /** The cover art: each app is drawn with the neutral palette only, so its identity is its composition. */
  Emblem: ComponentType;
}

export const APPS: CortexApp[] = [
  {
    name: "MyCortex",
    version: "0.1.0",
    summary: "Voice assistant for the desktop: Gemini Live, optional camera and local tools.",
    source: { kind: "beta", app: "mycortex" },
    Emblem: MyCortexEmblem,
  },
  {
    name: "Cortex-Edit",
    version: "0.1.0",
    summary: "Editor app: timeline and operations.",
    source: {
      kind: "url",
      url: "https://github.com/C-rtex-ai/Cortex-Edit/releases/download/Installers/Cortex-Edit.Setup.0.1.0.exe",
    },
    Emblem: EditEmblem,
  },
];

const CHANNEL: Record<Source["kind"], string> = { url: "Public download", beta: "Beta access" };

/** What a card shows: ready, opening its installer, waiting for another card's, or failed. */
type CardState = "idle" | "busy" | "blocked" | "failed";
const STATUS: Record<CardState, string> = { idle: "Ready", busy: "Opening installer", blocked: "Waiting", failed: "Failed" };

/** The installer link of a source. A beta source needs the access token this install was activated with. */
async function installerLink(source: Source): Promise<string> {
  if (source.kind === "url") return source.url;
  const token = await tauriClient.betaAccessToken();
  if (!token) throw new Error("Beta access is not activated on this install.");
  const response = await fetch(`${BETA_API}/app_download`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ token, app: source.app }),
  });
  const body = (await response.json().catch(() => null)) as { ok?: unknown; url?: unknown; error?: unknown } | null;
  if (body !== null && body.ok === true && typeof body.url === "string") return body.url;
  if (body !== null && body.error === "unauthorized") throw new Error("Beta access is no longer valid. Activate it again.");
  throw new Error("The installer is not available right now.");
}

function DownloadIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true">
      <path d="M8 2v8m0 0L4.5 6.5M8 10l3.5-3.5M3 13.5h10" />
    </svg>
  );
}

function messageOf(error: unknown): string {
  return typeof error === "object" && error !== null && "message" in error && typeof error.message === "string"
    ? error.message
    : "The download could not be opened.";
}

/**
 * The Apps screen: one card per companion app. Install opens the installer link in the browser, which downloads it;
 * the Core opens only the links of its download allow-list.
 */
export function AppsView() {
  const [busy, setBusy] = useState<string | null>(null);
  const [failures, setFailures] = useState<Record<string, string>>({});

  const install = async (app: CortexApp) => {
    setBusy(app.name);
    setFailures((current) => ({ ...current, [app.name]: "" }));
    try {
      await tauriClient.openDownloadUrl(await installerLink(app.source));
    } catch (error) {
      setFailures((current) => ({ ...current, [app.name]: messageOf(error) }));
    } finally {
      setBusy(null);
    }
  };

  const stateOf = (app: CortexApp): CardState =>
    busy === app.name ? "busy" : busy !== null ? "blocked" : failures[app.name] ? "failed" : "idle";

  return (
    <div className={styles.stage}>
      <div className={styles.cards}>
        {APPS.map((app, index) => {
          const state = stateOf(app);
          return (
            <article
              key={app.name}
              className={styles.card}
              style={{ "--i": index } as CSSProperties}
              data-state={state}
              aria-busy={state === "busy"}
            >
              <div className={styles.cover}>
                <app.Emblem />
              </div>
              <div className={styles.body}>
                <div className={styles.head}>
                  <h2 className={styles.name}>{app.name}</h2>
                  <span className={styles.version} title={`Version ${app.version}`}>
                    v{app.version}
                  </span>
                </div>
                <div className={styles.meta}>
                  <span>{CHANNEL[app.source.kind]}</span>
                  <span className={styles.status} aria-live="polite">
                    <span className={styles.dot} aria-hidden="true" />
                    {STATUS[state]}
                  </span>
                </div>
                <p className={styles.summary}>{app.summary}</p>
                {failures[app.name] ? (
                  <p className={styles.error} role="alert">
                    {failures[app.name]}
                  </p>
                ) : null}
              </div>
              <div className={styles.footer}>
                <Button variant="primary" className={styles.install} disabled={busy !== null} onClick={() => void install(app)}>
                  {state === "busy" ? (
                    <>
                      <span className={styles.spinner} aria-hidden="true" />
                      Opening
                    </>
                  ) : state === "failed" ? (
                    "Try again"
                  ) : (
                    <>
                      <DownloadIcon />
                      Install
                    </>
                  )}
                </Button>
              </div>
            </article>
          );
        })}
      </div>
    </div>
  );
}

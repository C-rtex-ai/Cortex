import type { TerminalClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type { ErrorDto, TerminalSliceDto } from "../api/types";

/** The console sizes the Core accepts (ADR 0006). */
const MIN_COLS = 20;
const MAX_COLS = 400;
const MIN_ROWS = 5;
const MAX_ROWS = 200;
/** The most bytes of input one `write_terminal` takes. */
const MAX_INPUT_BYTES = 16 * 1024;
/**
 * How many more reads a finishing link makes (each waits at most the Core's
 * long-poll bound) before it gives up on hearing the session end.
 */
export const FINAL_READS = 8;
/** How long the box must keep its size before the Core is told. */
export const RESIZE_DEBOUNCE_MS = 150;

export interface TerminalSize {
  cols: number;
  rows: number;
}

/** What a link needs from the emulator; the link never touches xterm itself. */
export interface TerminalScreen {
  /** Bytes go to the emulator as bytes; text only for the notes the UI itself adds. */
  write(data: Uint8Array | string): void;
  /** What the emulator can show in its box now, or `null` while the box has no layout. */
  measure(): TerminalSize | null;
  /** Called only when the size changes. */
  resize(size: TerminalSize): void;
}

export interface TerminalLinkEvents {
  /** The Core says nothing more will come from the session. */
  onEnded(): void;
  /** A command failed. After a failed read the link is closed; after a failed write or resize it is not. */
  onError(error: ErrorDto): void;
}

/** A dim line, for the emulator, that says the Core's buffer dropped bytes before they were read. */
function droppedNote(bytes: number): string {
  return `\r\n\x1b[2m[${bytes} bytes of terminal output were dropped]\x1b[0m\r\n`;
}

/**
 * The dim line that ends a screen whose session is over. It also hides the cursor,
 * which focus would otherwise bring back; the `reset()` of the next session shows it.
 */
export const SESSION_ENDED_NOTE = "\r\n\x1b[2mSession ended.\x1b[0m\r\n\x1b[?25l";

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, Math.trunc(value)));
}

function decode(data: string): Uint8Array {
  const binary = atob(data);
  const bytes = new Uint8Array(binary.length);
  for (let index = 0; index < binary.length; index += 1) bytes[index] = binary.charCodeAt(index);
  return bytes;
}

function utf8Size(codePoint: number): number {
  return codePoint < 0x80 ? 1 : codePoint < 0x800 ? 2 : codePoint < 0x10000 ? 3 : 4;
}

/** The longest prefix of `text` that fits `maxBytes` of UTF-8 without cutting a character. */
function takeChunk(text: string, maxBytes: number): string {
  // A UTF-16 unit is at most 3 bytes of UTF-8, so a short text needs no counting.
  if (text.length * 3 <= maxBytes) return text;
  let bytes = 0;
  let end = 0;
  for (const char of text) {
    const size = utf8Size(char.codePointAt(0) ?? 0);
    if (bytes + size > maxBytes) break;
    bytes += size;
    end += char.length;
  }
  return text.slice(0, end);
}

/**
 * One attachment of an emulator to one terminal session of one Agent (ADR 0006).
 * It reads the session's bytes (one long poll at a time, from the cursor the Core
 * returned), sends keystrokes and size changes, and is dead for good once
 * closed: every result that arrives after `close()` is dropped, so a late answer
 * of an old session never reaches the screen, and the link never speaks for a
 * session other than the one it was made for.
 */
export class TerminalLink {
  private closed = false;
  /** The Agent left `READY`: no more input or resizes, only the last bytes. */
  private finishing = false;
  private readsLeft = Number.POSITIVE_INFINITY;
  private cursor: number | null = null;
  /** Keystrokes of the current animation frame, and any that came while a write was in flight. */
  private typed = "";
  private frame: number | null = null;
  private writing = false;
  /** The size the emulator shows. */
  private shown: TerminalSize;
  /** The size the Core's console has, as far as this link knows. */
  private sent: TerminalSize;
  private due: TerminalSize | null = null;
  private resizeTimer: ReturnType<typeof setTimeout> | undefined;
  private resizing = false;
  private resumeReading: (() => void) | null = null;

  constructor(
    private readonly api: TerminalClient,
    private readonly agentId: string,
    private readonly sessionId: string,
    /** The size the Core's console has now; the emulator must already have it. */
    initial: TerminalSize,
    private readonly screen: TerminalScreen,
    private readonly events: TerminalLinkEvents,
  ) {
    this.shown = initial;
    this.sent = initial;
  }

  /** Reads until the session ends, a read fails or the link is closed. */
  async read(): Promise<void> {
    while (!this.closed) {
      await this.untilVisible();
      if (this.closed) return;
      if (this.readsLeft <= 0) {
        this.close();
        this.events.onEnded();
        return;
      }
      this.readsLeft -= 1;
      let slice: TerminalSliceDto;
      let bytes: Uint8Array;
      try {
        slice = await this.api.readTerminal(this.agentId, this.sessionId, this.cursor);
        bytes = decode(slice.data);
      } catch (reason) {
        this.close();
        this.events.onError(toErrorDto(reason));
        return;
      }
      if (this.closed) return;
      this.cursor = slice.next;
      if (slice.dropped > 0) this.screen.write(droppedNote(slice.dropped));
      if (bytes.length > 0) this.screen.write(bytes);
      if (slice.ended) {
        this.close();
        this.events.onEnded();
        return;
      }
    }
  }

  /** Queues keystrokes; they are sent in order, at most 16 KiB per call, one call at a time. */
  send(data: string): void {
    if (this.closed || this.finishing || data === "") return;
    this.typed += data;
    this.frame ??= requestAnimationFrame(() => {
      this.frame = null;
      void this.flush();
    });
  }

  /**
   * Fits the emulator to its box, within the Core's limits, and tells the Core
   * once the size has settled (at once with `immediately`). A size the Core
   * already has is not sent again.
   */
  fit(immediately = false): void {
    if (this.closed || this.finishing) return;
    const measured = this.screen.measure();
    if (!measured || !Number.isFinite(measured.cols) || !Number.isFinite(measured.rows)) return;
    const size = {
      cols: clamp(measured.cols, MIN_COLS, MAX_COLS),
      rows: clamp(measured.rows, MIN_ROWS, MAX_ROWS),
    };
    if (size.cols !== this.shown.cols || size.rows !== this.shown.rows) {
      this.shown = size;
      this.screen.resize(size);
    }
    clearTimeout(this.resizeTimer);
    const settle = () => {
      this.due = size;
      void this.pushResize();
    };
    if (immediately) settle();
    else this.resizeTimer = setTimeout(settle, RESIZE_DEBOUNCE_MS);
  }

  /**
   * The Agent left `READY`: input and resizes stop, and reading goes on until
   * the Core says the session ended (at most `FINAL_READS` more reads), so the
   * last screen, which often says why the CLI stopped, stays visible.
   */
  finish(): void {
    if (this.closed || this.finishing) return;
    this.finishing = true;
    this.readsLeft = FINAL_READS;
    this.typed = "";
    clearTimeout(this.resizeTimer);
  }

  /** Stops reading, drops what was typed and not yet sent, and ignores every later answer. */
  close(): void {
    if (this.closed) return;
    this.closed = true;
    clearTimeout(this.resizeTimer);
    if (this.frame !== null) cancelAnimationFrame(this.frame);
    this.frame = null;
    this.typed = "";
    this.resumeReading?.();
  }

  /** Reading pauses while the window is hidden and goes on from the same cursor. */
  private untilVisible(): Promise<void> {
    if (document.visibilityState === "visible") return Promise.resolve();
    return new Promise((resolve) => {
      const resume = () => {
        document.removeEventListener("visibilitychange", onChange);
        this.resumeReading = null;
        resolve();
      };
      const onChange = () => {
        if (document.visibilityState === "visible") resume();
      };
      this.resumeReading = resume;
      document.addEventListener("visibilitychange", onChange);
    });
  }

  private async flush(): Promise<void> {
    if (this.writing) return;
    this.writing = true;
    try {
      while (!this.closed && this.typed !== "") {
        const chunk = takeChunk(this.typed, MAX_INPUT_BYTES);
        this.typed = this.typed.slice(chunk.length);
        await this.api.writeTerminal(this.agentId, this.sessionId, chunk);
      }
    } catch (reason) {
      this.typed = "";
      this.report(reason);
    } finally {
      this.writing = false;
    }
  }

  /** Sends the due size; sizes that come meanwhile coalesce into the last one, sent after it. */
  private async pushResize(): Promise<void> {
    if (this.resizing) return;
    this.resizing = true;
    try {
      while (!this.closed && this.due && (this.due.cols !== this.sent.cols || this.due.rows !== this.sent.rows)) {
        const size = this.due;
        this.due = null;
        await this.api.resizeTerminal(this.agentId, this.sessionId, size.cols, size.rows);
        this.sent = size;
      }
    } catch (reason) {
      this.report(reason);
    } finally {
      this.resizing = false;
    }
  }

  private report(reason: unknown): void {
    if (!this.closed) this.events.onError(toErrorDto(reason));
  }
}

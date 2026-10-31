import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createApplyButton, createBeta } from "../public/beta/beta.js";

const BASE = "https://api.test/beta";
const T0 = Date.parse("2026-10-14T12:00:00.000Z");
const iso = (ms) => new Date(ms).toISOString();
const json = (status, body) => ({ status, body });

const status = (over = {}) => json(200, { ok: true, capacity: 15, occupied: 3, held: 0, available: 12, ...over });
const codeSent = (over = {}) =>
  json(200, {
    ok: true,
    state: "code_sent",
    email: "ana@example.com",
    code_expires_at: iso(T0 + 10 * 60_000),
    resend_at: iso(T0 + 60_000),
    hold_expires_at: iso(T0 + 10 * 60_000),
    ...over,
  });
const verified = (over = {}) =>
  json(200, {
    ok: true,
    state: "verified",
    already_registered: false,
    access_token: "tok-123",
    access_expires_at: iso(T0 + 86_400_000),
    capacity: 15,
    participant: { name: "Ana", email: "ana@example.com", slot_no: 4, verified_at: iso(T0) },
    installer_available: true,
    ...over,
  });
const failure = (httpStatus, error, extra = {}) => json(httpStatus, { ok: false, error, ...extra });
const SHA = "0123456789abcdef".repeat(4);
const INSTALLER = {
  version: "0.2.0",
  file_name: "Cortex_0.2.0_x64-setup.exe",
  size_bytes: 3_250_586,
  sha256: SHA,
  published_at: iso(T0 - 3_600_000),
};
const access = (over = {}) =>
  json(200, {
    ok: true,
    capacity: 15,
    access_expires_at: iso(T0 + 86_400_000),
    participant: { name: "Ana", email: "ana@example.com", slot_no: 4, verified_at: iso(T0) },
    installer_available: true,
    installer: INSTALLER,
    ...over,
  });

// A handler is a response, a queue of responses (the last one repeats) or a function returning one.
function createApi(handlers = {}) {
  const calls = [];
  const unexpected = [];
  const fetch = vi.fn(async (url, init = {}) => {
    const method = init.method ?? "GET";
    const path = url.startsWith(BASE) ? url.slice(BASE.length) : url;
    const key = `${method} ${path}`;
    const body = init.body ? JSON.parse(init.body) : null;
    calls.push({ key, body, headers: init.headers });
    let handler = handlers[key];
    if (Array.isArray(handler)) handler = handler.length > 1 ? handler.shift() : handler[0];
    if (typeof handler === "function") handler = await handler(body);
    if (!handler) {
      unexpected.push(key);
      throw new TypeError(`no route for ${key}`);
    }
    return { ok: handler.status >= 200 && handler.status < 300, status: handler.status, json: async () => handler.body };
  });
  return {
    fetch,
    calls,
    unexpected,
    count: (key) => calls.filter((c) => c.key === key).length,
    last: (key) => calls.filter((c) => c.key === key).at(-1),
  };
}

function memoryStore(initial = {}) {
  const data = new Map(Object.entries(initial));
  return {
    getItem: (k) => (data.has(k) ? data.get(k) : null),
    setItem: (k, v) => void data.set(k, String(v)),
    removeItem: (k) => void data.delete(k),
  };
}

const brokenStore = {
  getItem() {
    throw new Error("blocked");
  },
  setItem() {
    throw new Error("blocked");
  },
  removeItem() {
    throw new Error("blocked");
  },
};

let current;

async function settle() {
  await vi.advanceTimersByTimeAsync(0);
}

async function boot({ handlers, storage = memoryStore(), session = memoryStore(), wait = true } = {}) {
  document.body.innerHTML = '<section id="beta"><div id="beta-app"><p class="beta-nojs">Registration needs JavaScript.</p></div></section>';
  const root = document.getElementById("beta-app");
  const api = createApi(handlers);
  const navigate = vi.fn();
  const beta = createBeta({ root, apiBase: BASE, fetch: api.fetch, storage, session, navigate });
  current = { beta, api };
  const started = beta.start();
  await settle();
  if (wait) await started;
  await settle();
  return { root, api, navigate, storage, session, beta };
}

const text = (root) => root.textContent.replace(/\s+/g, " ").trim();
const btn = (root, label) => [...root.querySelectorAll("button")].find((b) => b.textContent.includes(label));
const field = (root, key) => root.querySelector(`input[name="${key}"]`);

function type(el, value) {
  el.value = value;
  el.dispatchEvent(new Event("input", { bubbles: true }));
}

async function click(root, label) {
  const b = typeof label === "string" ? btn(root, label) : label;
  expect(b, `button "${label}"`).toBeTruthy();
  b.click();
  await settle();
}

async function fillRegister(root, name = "Ana", email = "ana@example.com") {
  type(field(root, "name"), name);
  type(field(root, "email"), email);
  await click(root, "Send code");
}

async function toVerify(h) {
  await fillRegister(h.root);
  expect(text(h.root)).toContain("We sent a 6-digit code");
}

async function confirm(root, code = "123456") {
  type(field(root, "code"), code);
  await click(root, "Confirm");
}

const baseHandlers = (more = {}) => ({
  "GET /status": status(),
  "POST /register": codeSent(),
  "POST /verify": verified(),
  // The installer's details are read after a verify, from /access.
  "POST /access": access(),
  ...more,
});

beforeEach(() => {
  vi.useFakeTimers({ now: T0 });
});

afterEach(() => {
  current?.beta.destroy();
  expect(current?.api.unexpected ?? []).toEqual([]);
  current = undefined;
  vi.useRealTimers();
});

describe("availability", () => {
  it("shows a neutral placeholder while loading, then the real count", async () => {
    let release;
    const pending = new Promise((resolve) => (release = resolve));
    const h = await boot({
      handlers: baseHandlers({ "GET /status": () => pending }),
      wait: false,
    });
    expect(text(h.root)).toContain("Checking availability");
    expect(text(h.root)).not.toMatch(/\d+ of \d+ places/);
    release(status({ held: 2, available: 10 }));
    await settle();
    expect(text(h.root)).toContain("10 of 15 places open, 2 held while people confirm");
  });

  it("omits the held part when nobody is confirming", async () => {
    const h = await boot({ handlers: baseHandlers() });
    expect(text(h.root)).toContain("12 of 15 places open");
    expect(text(h.root)).not.toContain("held while");
  });

  it("says availability is unavailable when the request fails and keeps the form usable", async () => {
    const h = await boot({ handlers: baseHandlers({ "GET /status": failure(500, "server_error") }) });
    expect(text(h.root)).toContain("Availability unavailable");
    expect(btn(h.root, "Send code").disabled).toBe(false);
    expect(field(h.root, "name")).toBeTruthy();
  });

  it("replaces the static fallback text with the form", async () => {
    const h = await boot({ handlers: baseHandlers() });
    expect(h.root.querySelector(".beta-nojs")).toBeNull();
  });

  it("refreshes every 30 seconds while the registration form is showing", async () => {
    const h = await boot({ handlers: baseHandlers({ "GET /status": [status(), status({ available: 7 })] }) });
    expect(h.api.count("GET /status")).toBe(1);
    await vi.advanceTimersByTimeAsync(30_000);
    expect(h.api.count("GET /status")).toBe(2);
    expect(text(h.root)).toContain("7 of 15 places open");
  });

  it("does not poll while the page is hidden", async () => {
    const h = await boot({ handlers: baseHandlers() });
    const spy = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    await vi.advanceTimersByTimeAsync(60_000);
    spy.mockRestore();
    expect(h.api.count("GET /status")).toBe(1);
  });
});

describe("client validation", () => {
  it("blocks an empty submit and marks the fields", async () => {
    const h = await boot({ handlers: baseHandlers() });
    await click(h.root, "Send code");
    expect(h.api.count("POST /register")).toBe(0);
    for (const key of ["name", "email"]) {
      const input = field(h.root, key);
      expect(input.getAttribute("aria-invalid")).toBe("true");
      const described = document.getElementById(input.getAttribute("aria-describedby"));
      expect(described.textContent).not.toBe("");
    }
  });

  it("rejects a name longer than 80 characters and a malformed email", async () => {
    const h = await boot({ handlers: baseHandlers() });
    await fillRegister(h.root, "x".repeat(81), "not-an-email");
    expect(h.api.count("POST /register")).toBe(0);
    expect(field(h.root, "name").getAttribute("aria-invalid")).toBe("true");
    expect(field(h.root, "email").getAttribute("aria-invalid")).toBe("true");
  });

  it("clears a field error once the visitor edits that field", async () => {
    const h = await boot({ handlers: baseHandlers() });
    await click(h.root, "Send code");
    type(field(h.root, "name"), "Ana");
    expect(field(h.root, "name").hasAttribute("aria-invalid")).toBe(false);
  });

  it("gives every field error slot role=alert so a message is read even while the field has focus", async () => {
    const h = await boot({ handlers: baseHandlers({ "POST /verify": failure(400, "invalid_code", { attempts_left: 2 }) }) });
    const registerSlots = [...h.root.querySelectorAll(".beta-field-error")];
    expect(registerSlots).toHaveLength(2);
    for (const slot of registerSlots) expect(slot.getAttribute("role")).toBe("alert");

    await toVerify(h);
    const slot = document.getElementById(field(h.root, "code").id + "-error");
    expect(slot.getAttribute("role")).toBe("alert");
    await confirm(h.root);
    expect(slot.textContent).toBe("That code is not correct. 2 attempts left.");
    expect(slot.getAttribute("role")).toBe("alert");
    expect(document.activeElement).toBe(field(h.root, "code"));
  });

  it("trims the name and email it sends", async () => {
    const h = await boot({ handlers: baseHandlers() });
    await fillRegister(h.root, "  Ana  ", "  ana@example.com ");
    expect(h.api.last("POST /register").body).toEqual({ name: "Ana", email: "ana@example.com" });
  });

  it("checks the 6-digit code before calling the server", async () => {
    const h = await boot({ handlers: baseHandlers() });
    await toVerify(h);
    await confirm(h.root, "12ab");
    expect(h.api.count("POST /verify")).toBe(0);
    expect(field(h.root, "code").getAttribute("aria-invalid")).toBe("true");
  });
});

describe("register and verify", () => {
  it("sends JSON and lands in verification with countdowns", async () => {
    const h = await boot({ handlers: baseHandlers() });
    await fillRegister(h.root);
    const call = h.api.last("POST /register");
    expect(call.headers["Content-Type"]).toBe("application/json");
    expect(call.body).toEqual({ name: "Ana", email: "ana@example.com" });

    const t = text(h.root);
    expect(t).toContain("We sent a 6-digit code to ana@example.com");
    expect(t).toContain("Code expires in 10:00");
    expect(t).toContain("Your place is held until");
    expect(btn(h.root, "Resend code in 1:00").disabled).toBe(true);

    await vi.advanceTimersByTimeAsync(5_000);
    expect(text(h.root)).toContain("Code expires in 9:55");
    expect(btn(h.root, "Resend code in 0:55")).toBeTruthy();
  });

  it("shows a busy button while the code is being sent", async () => {
    let release;
    const h = await boot({ handlers: baseHandlers({ "POST /register": () => new Promise((r) => (release = r)) }) });
    type(field(h.root, "name"), "Ana");
    type(field(h.root, "email"), "ana@example.com");
    const submit = btn(h.root, "Send code");
    submit.click();
    await settle();
    expect(submit.disabled).toBe(true);
    expect(submit.getAttribute("aria-busy")).toBe("true");
    expect(submit.textContent).toBe("Sending code…");
    release(codeSent());
    await settle();
    expect(text(h.root)).toContain("We sent a 6-digit code");
  });

  it("enables resend once resend_at passes and requests a new code", async () => {
    const h = await boot({
      handlers: baseHandlers({
        "POST /resend": codeSent({
          code_expires_at: iso(T0 + 70_000 + 10 * 60_000),
          resend_at: iso(T0 + 70_000 + 60_000),
          hold_expires_at: iso(T0 + 70_000 + 10 * 60_000),
        }),
      }),
    });
    await toVerify(h);
    expect(btn(h.root, "Resend code in").disabled).toBe(true);
    await vi.advanceTimersByTimeAsync(60_000);
    const resend = btn(h.root, "Resend code");
    expect(resend.disabled).toBe(false);
    expect(resend.textContent).toBe("Resend code");
    await click(h.root, resend);
    expect(h.api.last("POST /resend").body).toEqual({ email: "ana@example.com" });
    expect(text(h.root)).toContain("A new code was sent to ana@example.com");
    expect(text(h.root)).toContain("Your place is held until");
    expect(btn(h.root, "Resend code in").disabled).toBe(true);
  });

  it("goes to the success state with nothing kept in the browser until the visitor chooses", async () => {
    const h = await boot({ handlers: baseHandlers() });
    await toVerify(h);
    await confirm(h.root);
    expect(h.api.last("POST /verify").body).toEqual({ email: "ana@example.com", code: "123456" });
    const t = text(h.root);
    expect(t).toContain("Email confirmed");
    expect(t).toContain("You hold place 4 of 15");
    expect(btn(h.root, "Download for Windows").disabled).toBe(false);
    expect(h.storage.getItem("cortex.beta.access")).toBeNull();
    expect(h.session.getItem("cortex.beta.flow")).toBeNull();
    expect(h.api.count("GET /status")).toBeGreaterThanOrEqual(2);
    await click(h.root, "Keep in this browser");
    expect(h.storage.getItem("cortex.beta.access")).toBe("tok-123");
  });

  it("downloads through the stored token and navigates only to https URLs", async () => {
    const h = await boot({
      handlers: baseHandlers({
        "POST /download": [
          json(200, { ok: true, url: "https://files.test/cortex.exe?sig=abc", expires_in: 60 }),
          json(200, { ok: true, url: "http://files.test/cortex.exe", expires_in: 60 }),
          json(200, { ok: true, url: "javascript:alert(1)", expires_in: 60 }),
        ],
      }),
    });
    await toVerify(h);
    await confirm(h.root);

    await click(h.root, "Download for Windows");
    expect(h.api.last("POST /download").body).toEqual({ token: "tok-123" });
    expect(h.navigate).toHaveBeenCalledWith("https://files.test/cortex.exe?sig=abc");

    await click(h.root, "Download for Windows");
    await click(h.root, "Download for Windows");
    expect(h.navigate).toHaveBeenCalledTimes(1);
    expect(h.root.querySelector(".beta-error").textContent).toContain("download link was not valid");
  });

  it("says when the address already held a place", async () => {
    const h = await boot({ handlers: baseHandlers({ "POST /verify": verified({ already_registered: true }) }) });
    await toVerify(h);
    await confirm(h.root);
    const t = text(h.root);
    expect(t).toContain("Access restored");
    expect(t).toContain("already held a place");
    expect(t).toContain("restored in this browser");
    expect(t).toContain("4 of 15");
  });

  it("disables the install button with an explanation when the installer is not available", async () => {
    const h = await boot({
      handlers: baseHandlers({
        "POST /verify": verified({ installer_available: false }),
        "POST /access": access({ installer_available: false, installer: null }),
      }),
    });
    await toVerify(h);
    await confirm(h.root);
    expect(btn(h.root, "Download for Windows").disabled).toBe(true);
    expect(text(h.root)).toContain("installer is not published yet");
    await click(h.root, "Keep in this browser");
    expect(h.storage.getItem("cortex.beta.access")).toBe("tok-123");
  });

  it("handles installer_not_available at download time and keeps the access", async () => {
    const h = await boot({ handlers: baseHandlers({ "POST /download": failure(503, "installer_not_available") }) });
    await toVerify(h);
    await confirm(h.root);
    await click(h.root, "Keep in this browser");
    await click(h.root, "Download for Windows");
    expect(text(h.root)).toContain("installer is not published yet");
    expect(btn(h.root, "Download for Windows").disabled).toBe(true);
    expect(h.storage.getItem("cortex.beta.access")).toBe("tok-123");
    expect(h.navigate).not.toHaveBeenCalled();
  });

  it("treats any other 503 on download as an error and leaves the button usable", async () => {
    const h = await boot({
      handlers: baseHandlers({ "POST /download": [failure(503, "server_error"), json(503, undefined)] }),
    });
    await toVerify(h);
    await confirm(h.root);
    await click(h.root, "Keep in this browser");
    for (let i = 0; i < 2; i += 1) {
      await click(h.root, "Download for Windows");
      expect(h.root.querySelector(".beta-error").textContent).toContain("service returned an error");
      expect(text(h.root)).not.toContain("installer is not published yet");
      expect(btn(h.root, "Download for Windows").disabled).toBe(false);
    }
    expect(h.storage.getItem("cortex.beta.access")).toBe("tok-123");
    expect(h.navigate).not.toHaveBeenCalled();
  });

  it("keeps a newer token that another tab stored when this download is unauthorized", async () => {
    const storage = memoryStore();
    const h = await boot({
      storage,
      handlers: baseHandlers({
        "POST /download": () => {
          storage.setItem("cortex.beta.access", "tok-newer");
          return failure(401, "unauthorized");
        },
      }),
    });
    await toVerify(h);
    await confirm(h.root);
    await click(h.root, "Download for Windows");
    expect(storage.getItem("cortex.beta.access")).toBe("tok-newer");
    expect(text(h.root)).toContain("saved access is no longer valid");
    expect(field(h.root, "email")).toBeTruthy();
  });

  it("forgets the token and offers a sign-in code when the download is unauthorized", async () => {
    const h = await boot({ handlers: baseHandlers({ "POST /download": failure(401, "unauthorized") }) });
    await toVerify(h);
    await confirm(h.root);
    await click(h.root, "Download for Windows");
    expect(h.storage.getItem("cortex.beta.access")).toBeNull();
    expect(text(h.root)).toContain("Get a sign-in code");
    expect(text(h.root)).toContain("saved access is no longer valid");
    expect(field(h.root, "email")).toBeTruthy();
  });

  it("renders server and visitor text as text, never as markup", async () => {
    const h = await boot({
      handlers: baseHandlers({
        "POST /verify": verified({ participant: { name: "<img src=x onerror=alert(1)>", email: "a@b.co", slot_no: 2, verified_at: iso(T0) } }),
      }),
    });
    await toVerify(h);
    await confirm(h.root);
    expect(h.root.querySelector("img")).toBeNull();
    expect(text(h.root)).toContain("<img src=x onerror=alert(1)>");
  });

  it("returns to registration with the fields prefilled via 'Use a different email'", async () => {
    const h = await boot({ handlers: baseHandlers() });
    await toVerify(h);
    await click(h.root, "Use a different email");
    expect(field(h.root, "name").value).toBe("Ana");
    expect(field(h.root, "email").value).toBe("ana@example.com");
    expect(h.session.getItem("cortex.beta.flow")).toBeNull();
    expect(document.activeElement).toBe(field(h.root, "email"));
  });

  it("stays in verification after a reload", async () => {
    const session = memoryStore();
    const first = await boot({ handlers: baseHandlers(), session });
    await toVerify(first);
    first.beta.destroy();
    const stored = JSON.parse(session.getItem("cortex.beta.flow"));
    expect(Object.keys(stored).sort()).toEqual(["code_expires_at", "email", "hold_expires_at", "mode", "name", "resend_at", "skew"]);

    const second = await boot({ handlers: baseHandlers(), session });
    expect(text(second.root)).toContain("We sent a 6-digit code to ana@example.com");
    expect(second.api.count("GET /status")).toBe(0);
  });

  it("drops a registration and returns to the form, prefilled, once the hold has passed", async () => {
    const h = await boot({ handlers: baseHandlers() });
    await toVerify(h);
    await vi.advanceTimersByTimeAsync(9 * 60_000);
    expect(text(h.root)).toContain("Code expires in");
    await vi.advanceTimersByTimeAsync(60_000);
    expect(h.root.querySelector(".beta-error").textContent).toContain("reservation expired and the place was released");
    expect(text(h.root)).not.toContain("This code has expired");
    expect(field(h.root, "name").value).toBe("Ana");
    expect(field(h.root, "email").value).toBe("ana@example.com");
    expect(h.session.getItem("cortex.beta.flow")).toBeNull();
    expect(h.api.count("POST /resend")).toBe(0);
  });

  it("uses the code expiry when a registration has no hold date", async () => {
    const h = await boot({ handlers: baseHandlers({ "POST /register": codeSent({ hold_expires_at: null }) }) });
    await toVerify(h);
    await vi.advanceTimersByTimeAsync(10 * 60_000);
    expect(h.root.querySelector(".beta-error").textContent).toContain("reservation expired");
    expect(field(h.root, "email").value).toBe("ana@example.com");
  });

  it("keeps a registration in verification while a resend-extended hold lasts", async () => {
    const h = await boot({
      handlers: baseHandlers({
        "POST /resend": codeSent({
          code_expires_at: iso(T0 + 70_000 + 10 * 60_000),
          resend_at: iso(T0 + 70_000 + 60_000),
          hold_expires_at: iso(T0 + 70_000 + 10 * 60_000),
        }),
      }),
    });
    await toVerify(h);
    await vi.advanceTimersByTimeAsync(60_000);
    await click(h.root, btn(h.root, "Resend code"));
    await vi.advanceTimersByTimeAsync(9 * 60_000);
    expect(text(h.root)).toContain("Code expires in");
    expect(field(h.root, "code")).toBeTruthy();
  });

  it("still tells a restore sign-in to use Resend once its code has expired", async () => {
    const h = await boot({
      handlers: baseHandlers({
        "GET /status": status({ available: 0 }),
        "POST /restore": codeSent({ hold_expires_at: null }),
      }),
    });
    await click(h.root, "Get a sign-in code");
    type(field(h.root, "email"), "ana@example.com");
    await click(h.root, "Send code");
    await vi.advanceTimersByTimeAsync(11 * 60_000);
    expect(text(h.root)).toContain("This code has expired. Use Resend to get a new one.");
    expect(field(h.root, "code")).toBeTruthy();
    expect(btn(h.root, "Resend code").disabled).toBe(false);
  });

  it("drops a lapsed registration found in sessionStorage on load", async () => {
    const stored = { mode: "register", name: "Ana", email: "ana@example.com", code_expires_at: iso(T0 - 1000), resend_at: iso(T0 - 60_000), hold_expires_at: iso(T0 - 1000) };
    const session = memoryStore({ "cortex.beta.flow": JSON.stringify(stored) });
    const h = await boot({ handlers: baseHandlers(), session });
    expect(h.root.querySelector(".beta-error").textContent).toContain("reservation expired and the place was released");
    expect(field(h.root, "name").value).toBe("Ana");
    expect(field(h.root, "email").value).toBe("ana@example.com");
    expect(session.getItem("cortex.beta.flow")).toBeNull();
    expect(h.api.count("GET /status")).toBeGreaterThanOrEqual(1);
  });

  it("keeps the saved-access notice when a lapsed registration is dropped on load", async () => {
    const stored = { mode: "register", name: "Ana", email: "ana@example.com", code_expires_at: iso(T0 - 1000), resend_at: iso(T0 - 60_000), hold_expires_at: iso(T0 - 1000) };
    const h = await boot({
      storage: memoryStore({ "cortex.beta.access": "tok-abc" }),
      session: memoryStore({ "cortex.beta.flow": JSON.stringify(stored) }),
      handlers: baseHandlers({ "POST /access": () => { throw new TypeError("offline"); } }),
    });
    expect(text(h.root)).toContain("Could not check your saved access");
    expect(h.root.querySelector(".beta-error").textContent).toContain("reservation expired");
    expect(field(h.root, "email").value).toBe("ana@example.com");
  });

  it("measures server time, so a browser clock 15 minutes fast does not end a fresh reservation", async () => {
    // The browser thinks it is T0 + 15 min; the server says it is T0 and the code expires at T0 + 10 min.
    vi.setSystemTime(T0 + 15 * 60_000);
    const h = await boot({ handlers: baseHandlers({ "POST /register": codeSent({ server_time: iso(T0) }) }) });
    await toVerify(h);
    expect(text(h.root)).toContain("Code expires in 10:00");
    const saved = JSON.parse(h.session.getItem("cortex.beta.flow"));
    expect(saved.skew).toBe(-15 * 60_000);
    await vi.advanceTimersByTimeAsync(9 * 60_000);
    expect(text(h.root)).toContain("Code expires in 1:00");
    await vi.advanceTimersByTimeAsync(61_000);
    expect(text(h.root)).toContain("reservation expired");
    expect(field(h.root, "name")).toBeTruthy();
  });

  it("keeps an expired restore flow from sessionStorage in verification on load", async () => {
    const stored = { mode: "restore", name: "", email: "ana@example.com", code_expires_at: iso(T0 - 1000), resend_at: iso(T0 - 60_000), hold_expires_at: null };
    const session = memoryStore({ "cortex.beta.flow": JSON.stringify(stored) });
    const h = await boot({ handlers: baseHandlers(), session });
    expect(text(h.root)).toContain("This code has expired");
    expect(field(h.root, "code")).toBeTruthy();
    expect(session.getItem("cortex.beta.flow")).not.toBeNull();
  });
});

describe("races while a request is in flight", () => {
  it("does not wedge the register form when the visitor leaves during a resend", async () => {
    let release;
    const h = await boot({ handlers: baseHandlers({ "POST /resend": () => new Promise((r) => (release = r)) }) });
    await toVerify(h);
    await vi.advanceTimersByTimeAsync(60_000);
    await click(h.root, btn(h.root, "Resend code"));
    await click(h.root, "Use a different email");
    expect(field(h.root, "name")).toBeTruthy();
    release(codeSent());
    await settle();
    expect(field(h.root, "name").value).toBe("Ana");
    expect(text(h.root)).not.toContain("A new code was sent");
    expect(h.root.querySelector(".beta-error").textContent).toBe("");
    expect(h.session.getItem("cortex.beta.flow")).toBeNull();
    await click(h.root, "Send code");
    expect(h.api.count("POST /register")).toBe(2);
    expect(text(h.root)).toContain("We sent a 6-digit code");
  });

  it("shows no error on the register form when a resend fails after the visitor left", async () => {
    let release;
    const h = await boot({ handlers: baseHandlers({ "POST /resend": () => new Promise((r) => (release = r)) }) });
    await toVerify(h);
    await vi.advanceTimersByTimeAsync(60_000);
    await click(h.root, btn(h.root, "Resend code"));
    await click(h.root, "Use a different email");
    release(failure(429, "cooldown", { retry_after: 20 }));
    await settle();
    expect(h.root.querySelector(".beta-error").textContent).toBe("");
    expect(field(h.root, "name").value).toBe("Ana");
    expect(h.session.getItem("cortex.beta.flow")).toBeNull();
  });

  it("ignores a failed verify that returns after the visitor left", async () => {
    let release;
    const h = await boot({ handlers: baseHandlers({ "POST /verify": () => new Promise((r) => (release = r)) }) });
    await toVerify(h);
    type(field(h.root, "code"), "123456");
    await click(h.root, "Confirm");
    await click(h.root, "Use a different email");
    release(failure(400, "invalid_code", { attempts_left: 1 }));
    await settle();
    expect(field(h.root, "name")).toBeTruthy();
    expect(h.root.querySelector(".beta-error").textContent).toBe("");
    expect(text(h.root)).not.toContain("not correct");
  });

  it("ignores an expired reply to a verify that returns after the visitor left", async () => {
    let release;
    const h = await boot({ handlers: baseHandlers({ "POST /verify": () => new Promise((r) => (release = r)) }) });
    await toVerify(h);
    type(field(h.root, "code"), "123456");
    await click(h.root, "Confirm");
    await click(h.root, "Use a different email");
    release(failure(410, "expired"));
    await settle();
    expect(h.root.querySelector(".beta-error").textContent).toBe("");
    expect(field(h.root, "email").value).toBe("ana@example.com");
  });

  it("still completes a verify that succeeds after the visitor left", async () => {
    let release;
    const h = await boot({ handlers: baseHandlers({ "POST /verify": () => new Promise((r) => (release = r)) }) });
    await toVerify(h);
    type(field(h.root, "code"), "123456");
    await click(h.root, "Confirm");
    await click(h.root, "Use a different email");
    release(verified());
    await settle();
    expect(text(h.root)).toContain("Email confirmed");
    expect(h.storage.getItem("cortex.beta.access")).toBeNull();
    await click(h.root, "Keep in this browser");
    expect(h.storage.getItem("cortex.beta.access")).toBe("tok-123");
  });
});

describe("keeping access in this browser", () => {
  it("does not keep access when the visitor says not now, and the download still works", async () => {
    const h = await boot({
      handlers: baseHandlers({
        "POST /download": json(200, { ok: true, url: "https://files.test/cortex.exe?sig=abc", expires_in: 60 }),
      }),
    });
    await toVerify(h);
    await confirm(h.root);
    await click(h.root, "Not now");
    expect(h.storage.getItem("cortex.beta.access")).toBeNull();
    expect(text(h.root)).toContain("This browser does not keep your access");
    await click(h.root, "Download for Windows");
    expect(h.api.last("POST /download").body).toEqual({ token: "tok-123" });
    expect(h.navigate).toHaveBeenCalledWith("https://files.test/cortex.exe?sig=abc");
  });

  it("forgets the access kept in this browser when the visitor asks", async () => {
    const h = await boot({ handlers: baseHandlers(), storage: memoryStore({ "cortex.beta.access": "tok-abc" }) });
    expect(text(h.root)).toContain("This browser keeps your access");
    await click(h.root, "Forget this browser");
    expect(h.storage.getItem("cortex.beta.access")).toBeNull();
    expect(text(h.root)).toContain("This browser does not keep your access");
  });

  it("removes a token kept for an earlier visit when a new verification completes", async () => {
    const storage = memoryStore();
    const h = await boot({ handlers: baseHandlers(), storage });
    storage.setItem("cortex.beta.access", "tok-old");
    await toVerify(h);
    await confirm(h.root);
    expect(storage.getItem("cortex.beta.access")).toBeNull();
  });

  it("says so when this browser cannot keep access", async () => {
    const h = await boot({ handlers: baseHandlers(), storage: brokenStore });
    await toVerify(h);
    await confirm(h.root);
    await click(h.root, "Keep in this browser");
    expect(text(h.root)).toContain("Your browser did not save your access");
    expect(btn(h.root, "Download for Windows").disabled).toBe(false);
  });
});

describe("full capacity", () => {
  it("shows the full state when status reports no open place", async () => {
    const h = await boot({ handlers: baseHandlers({ "GET /status": status({ available: 0, occupied: 15 }) }) });
    const t = text(h.root);
    expect(t).toContain("All 15 places are taken");
    expect(field(h.root, "name")).toBeNull();
    expect(btn(h.root, "Get a sign-in code")).toBeTruthy();
  });

  it("explains the race when the last place goes to someone else", async () => {
    const h = await boot({
      handlers: baseHandlers({
        "GET /status": [status({ available: 1, occupied: 14 }), status({ available: 0, occupied: 15 })],
        "POST /register": failure(409, "full"),
      }),
    });
    expect(text(h.root)).toContain("1 of 15 places open");
    await fillRegister(h.root);
    const alert = h.root.querySelector(".beta-error");
    expect(alert.textContent).toContain("last open place was claimed by another registration");
    expect(text(h.root)).toContain("All 15 places are taken");
    expect(field(h.root, "name")).toBeNull();
  });

  it("does not claim a race when the visitor never saw an open place", async () => {
    const h = await boot({
      handlers: baseHandlers({ "GET /status": failure(500, "server_error"), "POST /register": failure(409, "full") }),
    });
    await fillRegister(h.root);
    expect(h.root.querySelector(".beta-error").textContent).toBe("");
    expect(text(h.root)).toContain("All 15 places are taken");
  });

  it("switches to the full state when a poll reports no open place", async () => {
    const h = await boot({ handlers: baseHandlers({ "GET /status": [status(), status({ available: 0 })] }) });
    expect(field(h.root, "name")).toBeTruthy();
    await vi.advanceTimersByTimeAsync(30_000);
    expect(text(h.root)).toContain("All 15 places are taken");
  });

  it("restores a place from the full state with a sign-in code", async () => {
    const h = await boot({
      handlers: baseHandlers({
        "GET /status": status({ available: 0 }),
        "POST /restore": codeSent({ hold_expires_at: null }),
        "POST /resend": codeSent({ hold_expires_at: null, resend_at: iso(T0 + 120_000) }),
        "POST /verify": verified({ already_registered: true }),
      }),
    });
    await click(h.root, "Get a sign-in code");
    type(field(h.root, "email"), "ana@example.com");
    await click(h.root, "Send code");
    expect(h.api.last("POST /restore").body).toEqual({ email: "ana@example.com" });
    const t = text(h.root);
    expect(t).toContain("If ana@example.com holds a place, we sent a 6-digit code to it");
    expect(t).not.toContain("held until");

    await vi.advanceTimersByTimeAsync(60_000);
    await click(h.root, btn(h.root, "Resend code"));
    expect(h.api.count("POST /resend")).toBe(1);
    expect(text(h.root)).toContain("If ana@example.com holds a place, a new code is on its way.");
    expect(text(h.root)).not.toContain("A new code was sent");

    await confirm(h.root);
    expect(text(h.root)).toContain("Access restored");
    await click(h.root, "Keep in this browser");
    expect(h.storage.getItem("cortex.beta.access")).toBe("tok-123");
  });

  it("goes back from the restore form through the register flow and refreshes the availability", async () => {
    const h = await boot({ handlers: baseHandlers({ "GET /status": [status(), status({ available: 0, occupied: 15 })] }) });
    expect(h.api.count("GET /status")).toBe(1);
    await click(h.root, "Get a sign-in code");
    expect(field(h.root, "name")).toBeNull();
    await click(h.root, "Back");
    expect(h.api.count("GET /status")).toBe(2);
    expect(text(h.root)).toContain("All 15 places are taken");
  });

  it("goes back from the restore form to the register form when places are open", async () => {
    const h = await boot({ handlers: baseHandlers() });
    await click(h.root, "Get a sign-in code");
    await click(h.root, "Back");
    expect(field(h.root, "name")).toBeTruthy();
    expect(text(h.root)).toContain("12 of 15 places open");
  });

  it("validates the email on the restore form", async () => {
    const h = await boot({ handlers: baseHandlers({ "GET /status": status({ available: 0 }) }) });
    await click(h.root, "Get a sign-in code");
    type(field(h.root, "email"), "nope");
    await click(h.root, "Send code");
    expect(h.api.count("POST /restore")).toBe(0);
    expect(field(h.root, "email").getAttribute("aria-invalid")).toBe("true");
  });
});

describe("errors and recovery", () => {
  it("shows attempts left for an invalid code, on the code field", async () => {
    const h = await boot({ handlers: baseHandlers({ "POST /verify": failure(400, "invalid_code", { attempts_left: 2 }) }) });
    await toVerify(h);
    await confirm(h.root);
    const code = field(h.root, "code");
    expect(code.getAttribute("aria-invalid")).toBe("true");
    expect(document.getElementById(code.getAttribute("aria-describedby")).textContent).toBe("That code is not correct. 2 attempts left.");
  });

  it("points to Resend when the code has expired", async () => {
    const h = await boot({ handlers: baseHandlers({ "POST /verify": failure(400, "code_expired") }) });
    await toVerify(h);
    await confirm(h.root);
    const alert = h.root.querySelector(".beta-error");
    expect(alert.textContent).toContain("expired");
    expect(alert.textContent).toContain("Resend");
  });

  it("points to Resend after too many wrong attempts", async () => {
    const h = await boot({ handlers: baseHandlers({ "POST /verify": failure(429, "too_many_attempts") }) });
    await toVerify(h);
    await confirm(h.root);
    const alert = h.root.querySelector(".beta-error");
    expect(alert.textContent).toContain("Too many wrong codes");
    expect(alert.textContent).toContain("Resend");
  });

  it("returns to registration, prefilled, when the reservation expired", async () => {
    const h = await boot({ handlers: baseHandlers({ "POST /verify": failure(410, "expired") }) });
    await toVerify(h);
    await confirm(h.root);
    expect(h.root.querySelector(".beta-error").textContent).toContain("reservation expired and the place was released");
    expect(field(h.root, "name").value).toBe("Ana");
    expect(field(h.root, "email").value).toBe("ana@example.com");
    expect(h.session.getItem("cortex.beta.flow")).toBeNull();
  });

  it("returns to registration when resend finds the reservation expired", async () => {
    const h = await boot({ handlers: baseHandlers({ "POST /resend": failure(410, "expired") }) });
    await toVerify(h);
    await vi.advanceTimersByTimeAsync(60_000);
    await click(h.root, btn(h.root, "Resend code"));
    expect(h.root.querySelector(".beta-error").textContent).toContain("reservation expired");
    expect(field(h.root, "email").value).toBe("ana@example.com");
  });

  it("reports a failed email delivery and says no place was reserved", async () => {
    const h = await boot({ handlers: baseHandlers({ "POST /register": failure(502, "email_delivery_failed") }) });
    await fillRegister(h.root);
    const alert = h.root.querySelector(".beta-error");
    expect(alert.textContent).toContain("no place was reserved");
    expect(alert.textContent).toContain("Check the address");
    expect(field(h.root, "email").value).toBe("ana@example.com");
  });

  it("reports that email is not configured", async () => {
    const h = await boot({ handlers: baseHandlers({ "POST /register": failure(503, "email_not_configured") }) });
    await fillRegister(h.root);
    const alert = h.root.querySelector(".beta-error");
    expect(alert.textContent).toContain("temporarily unavailable");
    expect(alert.textContent).toContain("No place was reserved");
  });

  it("reports a network failure and lets the visitor retry", async () => {
    let fail = true;
    const h = await boot({
      handlers: baseHandlers({
        "POST /register": () => {
          if (fail) throw new TypeError("Failed to fetch");
          return codeSent();
        },
      }),
    });
    await fillRegister(h.root);
    expect(h.root.querySelector(".beta-error").textContent).toContain("Could not reach the server");
    expect(btn(h.root, "Send code").disabled).toBe(false);
    fail = false;
    await click(h.root, "Send code");
    expect(text(h.root)).toContain("We sent a 6-digit code");
  });

  it("reports a service error for a 500", async () => {
    const h = await boot({ handlers: baseHandlers({ "POST /register": failure(500, "server_error") }) });
    await fillRegister(h.root);
    expect(h.root.querySelector(".beta-error").textContent).toContain("service returned an error");
  });

  it("treats a non-JSON failure as a service error", async () => {
    const h = await boot({ handlers: baseHandlers({ "POST /register": json(502, undefined) }) });
    await fillRegister(h.root);
    expect(h.root.querySelector(".beta-error").textContent).toContain("service returned an error");
  });

  it("tells the visitor how long to wait when rate limited", async () => {
    const h = await boot({ handlers: baseHandlers({ "POST /register": failure(429, "rate_limited", { retry_after: 42 }) }) });
    await fillRegister(h.root);
    expect(h.root.querySelector(".beta-error").textContent).toContain("Wait 42 seconds");
  });

  it("tells the visitor to wait during a resend cooldown and moves the countdown", async () => {
    const h = await boot({ handlers: baseHandlers({ "POST /resend": failure(429, "cooldown", { retry_after: 20 }) }) });
    await toVerify(h);
    await vi.advanceTimersByTimeAsync(60_000);
    await click(h.root, btn(h.root, "Resend code"));
    expect(h.root.querySelector(".beta-error").textContent).toContain("Wait 20 seconds");
    expect(btn(h.root, "Resend code in 0:20").disabled).toBe(true);
  });

  it("explains the hourly cap, not a recent send, when the cooldown wait is longer than a minute", async () => {
    const h = await boot({
      handlers: baseHandlers({
        "POST /resend": [failure(429, "cooldown", { retry_after: 60 }), failure(429, "cooldown", { retry_after: 1500 })],
      }),
    });
    await toVerify(h);
    await vi.advanceTimersByTimeAsync(60_000);
    await click(h.root, btn(h.root, "Resend code"));
    expect(h.root.querySelector(".beta-error").textContent).toContain("A code was sent a moment ago. Wait 60 seconds");

    await vi.advanceTimersByTimeAsync(60_000);
    await click(h.root, btn(h.root, "Resend code"));
    const message = h.root.querySelector(".beta-error").textContent;
    expect(message).toContain("Too many codes were requested for this address");
    expect(message).toContain("25 minutes");
    expect(message).not.toContain("moment ago");
    expect(btn(h.root, "Resend code in 25:00").disabled).toBe(true);
  });

  it("says too many incorrect codes for this address when the daily cap carries a wait", async () => {
    const h = await boot({
      handlers: baseHandlers({
        "POST /verify": [failure(429, "too_many_attempts", { retry_after: 1800 }), failure(429, "too_many_attempts", { retry_after: 10_800 })],
      }),
    });
    await toVerify(h);
    await confirm(h.root);
    let message = h.root.querySelector(".beta-error").textContent;
    expect(message).toContain("Too many incorrect codes were entered for this address");
    expect(message).toContain("Try again in 30 minutes");
    expect(message).not.toContain("Resend");

    await confirm(h.root);
    message = h.root.querySelector(".beta-error").textContent;
    expect(message).toContain("Try again in 3 hours");
  });

  it("keeps the Resend hint when the attempts of this code are used up without a wait", async () => {
    const h = await boot({ handlers: baseHandlers({ "POST /verify": failure(429, "too_many_attempts") }) });
    await toVerify(h);
    await confirm(h.root);
    expect(h.root.querySelector(".beta-error").textContent).toBe("Too many wrong codes. Use Resend to get a new one.");
  });

  it("treats a rate limit for too many places held from this network like any other wait", async () => {
    const h = await boot({ handlers: baseHandlers({ "POST /register": failure(429, "rate_limited", { retry_after: 600 }) }) });
    await fillRegister(h.root);
    expect(h.root.querySelector(".beta-error").textContent).toBe("Too many attempts. Wait 10 minutes and try again.");
    expect(btn(h.root, "Send code").disabled).toBe(false);
  });

  it("releases the place and says so when a resend email fails and the place was released", async () => {
    const h = await boot({ handlers: baseHandlers({ "POST /resend": failure(502, "email_delivery_failed", { released: true }) }) });
    await toVerify(h);
    await vi.advanceTimersByTimeAsync(60_000);
    await click(h.root, btn(h.root, "Resend code"));
    expect(h.root.querySelector(".beta-error").textContent).toBe(
      "The code email could not be sent, so the place was released. Check the address and register again.",
    );
    expect(field(h.root, "name").value).toBe("Ana");
    expect(field(h.root, "email").value).toBe("ana@example.com");
    expect(h.session.getItem("cortex.beta.flow")).toBeNull();
  });

  it("stays in verification with the cooldown on when a resend email fails and the place is kept", async () => {
    const h = await boot({
      handlers: baseHandlers({ "POST /resend": [failure(502, "email_delivery_failed", { released: false }), codeSent()] }),
    });
    await toVerify(h);
    await vi.advanceTimersByTimeAsync(60_000);
    await click(h.root, btn(h.root, "Resend code"));
    const message = h.root.querySelector(".beta-error").textContent;
    expect(message).toContain("new code could not be sent");
    expect(message).toContain("earlier code no longer works");
    expect(field(h.root, "code")).toBeTruthy();
    expect(JSON.parse(h.session.getItem("cortex.beta.flow")).resend_at).toBe(iso(T0 + 120_000));
    expect(btn(h.root, "Resend code in 1:00").disabled).toBe(true);

    await vi.advanceTimersByTimeAsync(60_000);
    expect(btn(h.root, "Resend code").disabled).toBe(false);
    await click(h.root, btn(h.root, "Resend code"));
    expect(h.api.count("POST /resend")).toBe(2);
  });

  it("stays in verification when a restore resend email fails", async () => {
    const h = await boot({
      handlers: baseHandlers({
        "GET /status": status({ available: 0 }),
        "POST /restore": codeSent({ hold_expires_at: null }),
        "POST /resend": failure(502, "email_delivery_failed", { released: false }),
      }),
    });
    await click(h.root, "Get a sign-in code");
    type(field(h.root, "email"), "ana@example.com");
    await click(h.root, "Send code");
    await vi.advanceTimersByTimeAsync(60_000);
    await click(h.root, btn(h.root, "Resend code"));
    expect(h.root.querySelector(".beta-error").textContent).toContain("earlier code no longer works");
    expect(field(h.root, "code")).toBeTruthy();
    expect(btn(h.root, "Resend code in 1:00").disabled).toBe(true);
  });

  it("shows server-side field errors on the matching field", async () => {
    const h = await boot({ handlers: baseHandlers({ "POST /register": failure(400, "invalid_email") }) });
    await fillRegister(h.root);
    expect(field(h.root, "email").getAttribute("aria-invalid")).toBe("true");
  });
});

describe("download panel", () => {
  async function verifiedPanel(more = {}, opts = {}) {
    const h = await boot({ handlers: baseHandlers(more), ...opts });
    await toVerify(h);
    await confirm(h.root);
    return h;
  }

  const fact = (root, label) => {
    const dt = [...root.querySelectorAll(".beta-facts dt")].find((el) => el.textContent === label);
    return dt?.nextElementSibling?.textContent.replace(/\s+/g, " ").trim() ?? null;
  };

  it("shows the published installer's version, architecture, requirements, size and SHA-256", async () => {
    const h = await verifiedPanel();
    expect(h.api.last("POST /access").body).toEqual({ token: "tok-123" });
    expect(fact(h.root, "Version")).toBe("0.2.0");
    expect(fact(h.root, "Architecture")).toBe("x64");
    expect(fact(h.root, "Requirements")).toContain("Tested on Windows 11");
    expect(fact(h.root, "Requirements")).toContain("Windows 10 version 1809 or later, 64-bit");
    expect(fact(h.root, "Requirements")).toContain("untested");
    expect(fact(h.root, "Size")).toContain("3.1 MiB");
    expect(fact(h.root, "Size")).toContain("3,250,586 bytes");
    expect(fact(h.root, "SHA-256")).toContain(SHA);
    expect(h.root.querySelector(".beta-command").textContent).toBe(
      "Get-FileHash .\\Cortex_0.2.0_x64-setup.exe -Algorithm SHA256",
    );
    const t = text(h.root);
    expect(t).toContain("unsigned");
    expect(t).toContain("Run anyway");
    expect(t).toContain("Claude Code, Codex and OpenCode");
    expect(t).toContain("optional");
    expect(t).toContain("does not give you an account, a subscription or API credits");
    expect(t).not.toContain("v0.1.0");
    const docs = [...h.root.querySelectorAll("a")].find((a) => a.textContent === "Installation and troubleshooting");
    expect(docs.getAttribute("href")).toBe("/docs/installation.html#install-with-the-windows-installer");
    expect(btn(h.root, "Download for Windows").disabled).toBe(false);
  });

  it("says the details are loading, and keeps the button off until they arrive", async () => {
    let release;
    const h = await verifiedPanel({ "POST /access": () => new Promise((resolve) => (release = resolve)) });
    expect(text(h.root)).toContain("Loading installer details");
    expect(btn(h.root, "Download for Windows").disabled).toBe(true);
    release(access());
    await settle();
    expect(text(h.root)).not.toContain("Loading installer details");
    expect(btn(h.root, "Download for Windows").disabled).toBe(false);
  });

  it("drops installer details of an unexpected form", async () => {
    const h = await verifiedPanel({
      "POST /access": access({ installer: { ...INSTALLER, sha256: "not-a-hash", file_name: "../evil.exe" } }),
    });
    expect(fact(h.root, "SHA-256")).toBeNull();
    expect(fact(h.root, "Version")).toBeNull();
    expect(btn(h.root, "Download for Windows").disabled).toBe(true);
    expect(text(h.root)).toContain("not published yet");
  });

  it("keeps the download possible when the details fail to load, and loads them again on request", async () => {
    const h = await verifiedPanel({ "POST /access": [failure(500, "server_error"), access()] });
    expect(h.root.querySelector(".beta-error").textContent).toContain("Could not load the installer details");
    expect(btn(h.root, "Download for Windows").disabled).toBe(false);
    expect(fact(h.root, "Version")).toBeNull();
    await click(h.root, "Load the installer details again");
    expect(h.api.count("POST /access")).toBe(2);
    expect(fact(h.root, "Version")).toBe("0.2.0");
  });

  it("returns to the sign-in code when the token no longer works", async () => {
    const h = await verifiedPanel({ "POST /access": failure(401, "unauthorized") });
    expect(h.storage.getItem("cortex.beta.access")).toBeNull();
    expect(text(h.root)).toContain("saved access is no longer valid");
  });

  it("takes the description of the file being signed from the download answer", async () => {
    const newer = { ...INSTALLER, version: "0.2.1", file_name: "Cortex_0.2.1_x64-setup.exe" };
    const h = await verifiedPanel({
      "POST /download": json(200, { ok: true, url: "https://files.test/c.exe?sig=1", expires_in: 120, installer: newer }),
    });
    await click(h.root, "Download for Windows");
    expect(h.navigate).toHaveBeenCalledWith("https://files.test/c.exe?sig=1");
    expect(fact(h.root, "Version")).toBe("0.2.1");
  });

  it("copies the SHA-256 when the Clipboard API is there, and offers no button when it is not", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    try {
      const h = await verifiedPanel();
      await click(h.root, "Copy");
      expect(writeText).toHaveBeenCalledWith(SHA);
      expect(text(h.root)).toContain("SHA-256 copied");
      h.beta.destroy();

      Object.defineProperty(navigator, "clipboard", { value: undefined, configurable: true });
      const bare = await verifiedPanel();
      expect(btn(bare.root, "Copy")).toBeUndefined();
      expect(fact(bare.root, "SHA-256")).toContain(SHA);
    } finally {
      Object.defineProperty(navigator, "clipboard", { value: undefined, configurable: true });
    }
  });
});

describe("saved access", () => {
  it("restores access on load from a stored token", async () => {
    const storage = memoryStore({ "cortex.beta.access": "tok-abc" });
    const h = await boot({
      storage,
      handlers: {
        "POST /access": json(200, {
          ok: true,
          capacity: 15,
          access_expires_at: iso(T0 + 86_400_000),
          participant: { name: "Ana", email: "ana@example.com", slot_no: 9, verified_at: iso(T0) },
          installer_available: true,
          installer: INSTALLER,
        }),
      },
    });
    expect(h.api.last("POST /access").body).toEqual({ token: "tok-abc" });
    expect(h.api.count("POST /access")).toBe(1);
    expect(text(h.root)).toContain("Cortex_0.2.0_x64-setup.exe");
    const t = text(h.root);
    expect(t).toContain("Access restored");
    expect(t).toContain("9 of 15");
    expect(btn(h.root, "Download for Windows").disabled).toBe(false);
    expect(storage.getItem("cortex.beta.access")).toBe("tok-abc");
  });

  it("forgets the token on 401 and offers a sign-in code", async () => {
    const storage = memoryStore({ "cortex.beta.access": "tok-old" });
    const h = await boot({ storage, handlers: { "POST /access": failure(401, "unauthorized") } });
    expect(storage.getItem("cortex.beta.access")).toBeNull();
    expect(text(h.root)).toContain("saved access is no longer valid");
    expect(field(h.root, "email")).toBeTruthy();
  });

  it("keeps a newer token that another tab stored when the saved one is rejected on load", async () => {
    const storage = memoryStore({ "cortex.beta.access": "tok-old" });
    const h = await boot({
      storage,
      handlers: {
        "POST /access": () => {
          storage.setItem("cortex.beta.access", "tok-new");
          return failure(401, "unauthorized");
        },
      },
    });
    expect(storage.getItem("cortex.beta.access")).toBe("tok-new");
    expect(text(h.root)).toContain("saved access is no longer valid");
    expect(field(h.root, "email")).toBeTruthy();
  });

  it("keeps the token when the check fails for another reason", async () => {
    const storage = memoryStore({ "cortex.beta.access": "tok-abc" });
    const h = await boot({
      storage,
      handlers: { "POST /access": () => { throw new TypeError("offline"); }, "GET /status": status() },
    });
    expect(storage.getItem("cortex.beta.access")).toBe("tok-abc");
    expect(text(h.root)).toContain("Could not check your saved access");
    expect(field(h.root, "name")).toBeTruthy();
  });
});

describe("without storage", () => {
  it("completes the whole flow when storage throws", async () => {
    const h = await boot({
      handlers: baseHandlers({ "POST /download": json(200, { ok: true, url: "https://files.test/cortex.exe", expires_in: 60 }) }),
      storage: brokenStore,
      session: brokenStore,
    });
    await toVerify(h);
    await confirm(h.root);
    expect(text(h.root)).toContain("You hold place 4 of 15");
    await click(h.root, "Keep in this browser");
    expect(text(h.root)).toContain("lasts only until you leave this page");
    await click(h.root, "Download for Windows");
    expect(h.navigate).toHaveBeenCalledWith("https://files.test/cortex.exe");
  });

  it("works when storage is missing altogether", async () => {
    const h = await boot({ handlers: baseHandlers(), storage: null, session: null });
    await toVerify(h);
    expect(text(h.root)).toContain("Code expires in");
  });
});

describe("floating apply button", () => {
  function setupButton() {
    document.body.innerHTML =
      '<section class="hero"></section><section id="beta"><h2 id="beta-title" tabindex="-1">Beta</h2></section>';
    const watchers = new Map();
    const observe = (el, onChange) => watchers.set(el, onChange);
    const section = document.getElementById("beta");
    const apply = createApplyButton({ section, observe });
    return { apply, link: apply.element, onScreen: (el, on) => watchers.get(el)(on), section };
  }

  it("links to the beta section with the requested wording", () => {
    const { link } = setupButton();
    expect(link.getAttribute("href")).toBe("#beta");
    expect(link.textContent.replace(/\s+/g, " ").trim()).toBe("Apply now: Beta tester");
    expect(link.classList.contains("is-shown")).toBe(false);
  });

  it("shows from the top of the page while registration is open, and hides once the beta section is on screen", () => {
    const { apply, link, onScreen, section } = setupButton();
    apply.setView("register");
    // At the top of the page only the hero is visible: the button is already there.
    onScreen(section, false);
    expect(link.classList.contains("is-shown")).toBe(true);
    onScreen(section, true);
    expect(link.classList.contains("is-shown")).toBe(false);
    onScreen(section, false);
    expect(link.classList.contains("is-shown")).toBe(true);
    for (const view of ["full", "verify", "restore", "success", "loading"]) {
      apply.setView(view);
      expect(link.classList.contains("is-shown"), view).toBe(false);
    }
  });

  it("moves focus to the beta heading when clicked", () => {
    const { link } = setupButton();
    link.dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true }));
    expect(document.activeElement?.id).toBe("beta-title");
  });

  it("follows the registration views reported by the form", async () => {
    document.body.innerHTML = '<div id="beta-app"></div>';
    const views = [];
    const api = createApi(baseHandlers({ "GET /status": status({ available: 0, occupied: 15 }) }));
    const beta = createBeta({
      root: document.getElementById("beta-app"),
      apiBase: BASE,
      fetch: api.fetch,
      storage: memoryStore(),
      session: memoryStore(),
      onView: (view) => views.push(view),
    });
    current = { beta, api };
    await beta.start();
    await settle();
    expect(views).toEqual(["register", "full"]);
  });
});

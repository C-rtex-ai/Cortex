// Beta registration for the landing page. Vanilla DOM, no framework.
// Everything that comes from the server or the visitor reaches the page through textContent, never innerHTML.
// Tokens, codes and emails are never logged and never put in a URL.

const DEFAULT_API = "https://eooxtbkemotkrgvalman.supabase.co/functions/v1/beta";
const TOKEN_KEY = "cortex.beta.access";
const FLOW_KEY = "cortex.beta.flow";
const POLL_MS = 30_000;
const REQUEST_TIMEOUT_MS = 20_000;
const FALLBACK_CAPACITY = 15;
const RESEND_COOLDOWN_MS = 60_000;
const NAME_MAX = 80;
const EMAIL_RE = /^[^\s@]+@[^\s@]+\.[^\s@]+$/;
const CODE_RE = /^\d{6}$/;
const VERSION_RE = /^\d+\.\d+\.\d+$/;
const SHA256_RE = /^[0-9a-f]{64}$/;
const FILE_NAME_RE = /^[A-Za-z0-9._-]+\.exe$/;
const MIB = 1024 * 1024;
const COPIED_MS = 2000;
// Same origin as this page: the documentation site is served under /docs/.
const INSTALL_DOCS = "/docs/installation.html#install-with-the-windows-installer";
const REQUIREMENTS = "Tested on Windows 11. Windows 10 version 1809 or later, 64-bit, is the stated minimum but untested.";
const BYTES = new Intl.NumberFormat("en-US");

const MSG = {
  network: "Could not reach the server. Check your connection and try again.",
  server: "The service returned an error. Try again in a moment.",
  invalidName: "Enter your name, 1 to 80 characters.",
  invalidEmail: "Enter a valid email address.",
  invalidCode: "Enter the 6-digit code from the email.",
  invalidRequest: "The request was not accepted. Check what you entered and try again.",
  deliveryRegister: "The code email could not be sent, and no place was reserved. Check the address and try again.",
  deliveryOther: "The code email could not be sent. Check the address and try again.",
  deliveryReleased: "The code email could not be sent, so the place was released. Check the address and register again.",
  deliveryResend: "The new code could not be sent, and your earlier code no longer works. Wait for the countdown, then use Resend again.",
  notConfiguredRegister: "Registration is temporarily unavailable. No place was reserved. Try again later.",
  notConfiguredOther: "Sending codes is temporarily unavailable. Try again later.",
  codeExpired: "This code has expired. Use Resend to get a new one.",
  tooManyAttempts: "Too many wrong codes. Use Resend to get a new one.",
  reservationExpired: "Your reservation expired and the place was released. Register again to get a new code.",
  conflict: "The last open place was claimed by another registration moments before yours.",
  accessLost: "Your saved access is no longer valid. Enter your email to get a new sign-in code.",
  accessCheckFailed: "Could not check your saved access. Reload the page to try again.",
  notPublished: "The installer is not published yet. Your access stays saved in this browser.",
  notPublishedUnsaved: "The installer is not published yet. Your browser did not save your access, so it lasts only until you leave this page.",
  notSaved: "Your browser did not save your access, so it lasts only until you leave this page.",
  badLink: "The download link was not valid. Try again in a moment.",
  installerLoading: "Loading installer details…",
  installerCheckFailed: "Could not load the installer details. Try again in a moment.",
  copied: "SHA-256 copied.",
  copyFailed: "Could not copy automatically. The SHA-256 is selected; press Ctrl+C to copy it.",
};

let instances = 0;

function h(tag, attrs, ...kids) {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs ?? {})) {
    if (value === false || value == null) continue;
    if (key.startsWith("on")) el.addEventListener(key.slice(2), value);
    else el.setAttribute(key, value === true ? "" : String(value));
  }
  for (const kid of kids.flat()) if (kid != null && kid !== false) el.append(kid);
  return el;
}

function browserStorage(name) {
  try {
    return window[name] ?? null;
  } catch {
    return null;
  }
}

// Storage may be missing, blocked or full: every call is guarded and the page works without it.
function safeStore(store) {
  return {
    get(key) {
      try {
        return store ? store.getItem(key) : null;
      } catch {
        return null;
      }
    },
    set(key, value) {
      try {
        if (!store) return false;
        store.setItem(key, value);
        return true;
      } catch {
        return false;
      }
    },
    remove(key) {
      try {
        store?.removeItem(key);
      } catch {
        // storage unavailable
      }
    },
  };
}

function parseTime(iso) {
  const t = typeof iso === "string" ? Date.parse(iso) : NaN;
  return Number.isFinite(t) ? t : null;
}

function mmss(ms) {
  const s = Math.max(0, Math.ceil(ms / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

function clockTime(ms) {
  return new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

// Long waits in whole minutes, or in hours beyond 90 minutes.
function longWaitText(seconds) {
  const n = Math.ceil(Number(seconds));
  if (!(n > 0)) return "a while";
  if (n <= 5400) {
    const m = Math.ceil(n / 60);
    return `${m} minute${m === 1 ? "" : "s"}`;
  }
  const hours = Math.ceil(n / 3600);
  return `${hours} hour${hours === 1 ? "" : "s"}`;
}

// The installer description from the API, or null. Only these fields are read, and each must have the expected form.
function readInstaller(value) {
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  const { version, file_name: fileName, size_bytes: size, sha256 } = value;
  if (typeof version !== "string" || !VERSION_RE.test(version)) return null;
  if (typeof fileName !== "string" || fileName.length > 200 || !FILE_NAME_RE.test(fileName)) return null;
  if (!Number.isSafeInteger(size) || size < 1) return null;
  if (typeof sha256 !== "string" || !SHA256_RE.test(sha256)) return null;
  return { version, fileName, size, sha256 };
}

const mib = (bytes) => `${(bytes / MIB).toFixed(1)} MiB`;

function waitText(seconds) {
  const n = Math.ceil(Number(seconds));
  if (!(n > 0)) return "a moment";
  if (n <= 90) return `${n} second${n === 1 ? "" : "s"}`;
  return longWaitText(n);
}

const isFullError = (res) => res.status === 409 || res.data?.error === "full";
const isExpiredError = (res) => res.status === 410 || res.data?.error === "expired";
const isUnauthorized = (res) => res.status === 401 || res.data?.error === "unauthorized";

// Error code to copy. `field` names the input the message belongs to, when there is one.
function explain(res, ctx) {
  if (res.network) return { message: MSG.network };
  const code = res.data?.error;
  const register = ctx === "register";
  switch (code) {
    case "invalid_name":
      return { message: MSG.invalidName, field: "name" };
    case "invalid_email":
      return { message: MSG.invalidEmail, field: "email" };
    case "invalid_request":
      return ctx === "verify"
        ? { message: MSG.invalidCode, field: "code" }
        : { message: MSG.invalidRequest };
    case "invalid_code": {
      const left = Number(res.data?.attempts_left);
      const tail = Number.isFinite(left)
        ? left > 0
          ? ` ${left} attempt${left === 1 ? "" : "s"} left.`
          : " No attempts left. Use Resend to get a new code."
        : "";
      return { message: `That code is not correct.${tail}`, field: "code" };
    }
    case "code_expired":
      return { message: MSG.codeExpired };
    case "too_many_attempts":
      // retry_after means the daily cap of wrong codes for this address; without it only this code is used up.
      return Number(res.data?.retry_after) > 0
        ? { message: `Too many incorrect codes were entered for this address. Try again in ${longWaitText(res.data.retry_after)}.` }
        : { message: MSG.tooManyAttempts };
    case "rate_limited":
      return { message: `Too many attempts. Wait ${waitText(res.data?.retry_after)} and try again.` };
    case "cooldown":
      // Past the 60 s resend cooldown it is the hourly cap per address, so no code was just sent.
      return Number(res.data?.retry_after) > 60
        ? { message: `Too many codes were requested for this address. Try again in ${longWaitText(res.data.retry_after)}.` }
        : { message: `A code was sent a moment ago. Wait ${waitText(res.data?.retry_after)} before asking for another.` };
    case "email_delivery_failed":
      return { message: register ? MSG.deliveryRegister : MSG.deliveryOther };
    case "email_not_configured":
      return { message: register ? MSG.notConfiguredRegister : MSG.notConfiguredOther };
    case "installer_not_available":
      return { message: MSG.notPublished };
    default:
      return { message: MSG.server };
  }
}

export function createBeta(opts = {}) {
  const root = opts.root;
  const base = String(opts.apiBase ?? DEFAULT_API).replace(/\/+$/, "");
  const fetchFn = opts.fetch ?? ((...args) => globalThis.fetch(...args));
  const local = safeStore(opts.storage === undefined ? browserStorage("localStorage") : opts.storage);
  const session = safeStore(opts.session === undefined ? browserStorage("sessionStorage") : opts.session);
  const now = opts.now ?? (() => Date.now());
  const every = opts.setInterval ?? ((fn, ms) => globalThis.setInterval(fn, ms));
  const stopEvery = opts.clearInterval ?? ((id) => globalThis.clearInterval(id));
  const later = opts.setTimeout ?? ((fn, ms) => globalThis.setTimeout(fn, ms));
  const stopLater = opts.clearTimeout ?? ((id) => globalThis.clearTimeout(id));
  const navigate = opts.navigate ?? ((url) => window.location.assign(url));
  // Read when the panel is drawn: missing in insecure contexts and some browsers, where no copy button is offered.
  const clipboard = () => {
    const c = opts.clipboard !== undefined ? opts.clipboard : root.ownerDocument.defaultView?.navigator?.clipboard;
    return typeof c?.writeText === "function" ? c : null;
  };
  const doc = root.ownerDocument;
  const uid = `beta${++instances}`;

  const state = {
    view: "boot",
    name: "",
    email: "",
    flow: null, // { mode, name, email, code_expires_at, resend_at, hold_expires_at }
    status: null, // { capacity, occupied, held, available }
    statusState: "loading", // loading | ok | error
    lastAvailable: null,
    token: null,
    // { participant, capacity, alreadyRegistered, restored, saved, installerAvailable, installer, installerState }
    // installer: { version, fileName, size, sha256 } or null; installerState: loading | ok | error
    access: null,
    busy: false,
    expiryState: null,
  };
  let ui = {};
  let ticker = null;
  let poller = null;
  let statusPending = null;
  let installerPending = null;
  let destroyed = false;

  const notice = h("p", { class: "beta-notice", role: "status", "aria-live": "polite" });
  const host = h("div", { class: "beta-view" });

  // ---- network ----

  async function request(method, path, body) {
    const init = method === "GET" ? { method } : {
      method,
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body ?? {}),
    };
    const controller = typeof AbortController === "function" ? new AbortController() : null;
    const timer = controller ? later(() => controller.abort(), REQUEST_TIMEOUT_MS) : null;
    try {
      const res = await fetchFn(`${base}${path}`, controller ? { ...init, signal: controller.signal } : init);
      let data = null;
      try {
        data = await res.json();
      } catch {
        data = null;
      }
      return { network: false, status: res.status, data, ok: Boolean(res.ok && data && data.ok === true) };
    } catch {
      return { network: true, status: 0, data: null, ok: false };
    } finally {
      if (timer != null) stopLater(timer);
    }
  }

  // ---- storage ----

  function saveFlow() {
    const f = state.flow;
    if (!f) return;
    session.set(FLOW_KEY, JSON.stringify({
      mode: f.mode,
      name: f.name,
      email: f.email,
      code_expires_at: f.code_expires_at,
      resend_at: f.resend_at,
      hold_expires_at: f.hold_expires_at,
      skew: f.skew,
    }));
  }

  // Server clock minus this browser's clock, from the server_time the API sends with each code. Every comparison with a
  // server timestamp uses it, so a browser clock that is off does not end a reservation early or late.
  function skewFrom(data) {
    const server = parseTime(data?.server_time);
    if (server == null) return 0;
    const skew = server - now();
    return Math.abs(skew) < 86_400_000 ? skew : 0;
  }

  const serverNow = (f) => now() + (Number.isFinite(f?.skew) ? f.skew : 0);

  function readFlow() {
    const raw = session.get(FLOW_KEY);
    if (!raw) return null;
    try {
      const f = JSON.parse(raw);
      if ((f.mode !== "register" && f.mode !== "restore") || typeof f.email !== "string" || !f.email) return null;
      return {
        mode: f.mode,
        name: typeof f.name === "string" ? f.name : "",
        email: f.email,
        code_expires_at: f.code_expires_at ?? null,
        resend_at: f.resend_at ?? null,
        hold_expires_at: f.hold_expires_at ?? null,
        skew: Number.isFinite(f.skew) ? f.skew : 0,
      };
    } catch {
      return null;
    }
  }

  function dropFlow() {
    state.flow = null;
    session.remove(FLOW_KEY);
  }

  // Another tab may have stored a newer token since this one loaded: only remove the one this tab used.
  function forgetToken() {
    const mine = state.token;
    state.token = null;
    state.access = null;
    if (mine != null && local.get(TOKEN_KEY) === mine) local.remove(TOKEN_KEY);
  }

  // ---- rendering helpers ----

  const setNotice = (text) => {
    notice.textContent = text || "";
  };
  const setError = (text) => {
    if (ui.error) ui.error.textContent = text || "";
  };

  function setFieldError(key, message) {
    const input = ui.inputs?.[key];
    const slot = ui.fieldErrors?.[key];
    if (!input || !slot) return;
    slot.textContent = message;
    input.setAttribute("aria-invalid", "true");
    input.setAttribute("aria-describedby", slot.id);
  }

  function clearFieldError(key) {
    const input = ui.inputs?.[key];
    const slot = ui.fieldErrors?.[key];
    if (!input || !slot) return;
    slot.textContent = "";
    input.removeAttribute("aria-invalid");
    input.removeAttribute("aria-describedby");
  }

  function buildField(key, label, attrs, value = "") {
    const id = `${uid}-${key}`;
    const slot = h("p", { class: "beta-field-error", id: `${id}-error`, role: "alert" });
    const input = h("input", { id, name: key, class: "beta-input", "aria-required": "true", ...attrs });
    input.value = value;
    input.addEventListener("input", () => clearFieldError(key));
    ui.inputs[key] = input;
    ui.fieldErrors[key] = slot;
    return h("div", { class: "beta-field" }, h("label", { for: id }, label), input, slot);
  }

  function buildForm(onSubmit, ...children) {
    const form = h("form", { class: "beta-form", novalidate: true }, ...children);
    form.addEventListener("submit", (event) => {
      event.preventDefault();
      onSubmit();
    });
    return form;
  }

  const buildTitle = (text) => (ui.title = h("h3", { class: "beta-title", tabindex: "-1" }, text));
  const buildErrorSlot = () => (ui.error = h("div", { class: "beta-error", role: "alert" }));
  const linkButton = (label, onClick) => h("button", { type: "button", class: "beta-link", onclick: onClick }, label);
  const actionButton = (label, attrs = {}) => h("button", { type: "button", class: "btn", ...attrs }, label);

  // Runs `task` with the button in its busy state; one request at a time.
  async function busy(button, label, task) {
    if (state.busy) return;
    state.busy = true;
    const idle = button.textContent;
    button.disabled = true;
    button.setAttribute("aria-busy", "true");
    button.textContent = label;
    try {
      await task();
    } finally {
      state.busy = false;
      if (button.isConnected) {
        button.disabled = false;
        button.removeAttribute("aria-busy");
        button.textContent = idle;
        if (state.view === "verify") tick();
      }
    }
  }

  function reportError(res, ctx) {
    const { message, field } = explain(res, ctx);
    if (field && ui.fieldErrors?.[field]) {
      setError("");
      setFieldError(field, message);
      ui.inputs[field].focus();
    } else {
      setError(message);
    }
  }

  // ---- views ----

  function show(view, o = {}) {
    const build = { loading: buildLoading, register: buildRegister, verify: buildVerify, success: buildSuccess, full: buildFull, restore: buildRestore }[view];
    // Build first: if it throws, the current view, its ui maps and its ticker stay intact.
    const previous = ui;
    ui = { inputs: {}, fieldErrors: {} };
    let built;
    try {
      built = build();
    } catch (error) {
      ui = previous;
      throw error;
    }
    state.view = view;
    opts.onView?.(view);
    stopTicker();
    host.replaceChildren(built);
    setNotice(o.notice ?? "");
    if (o.error) setError(o.error);
    updateAvailability();
    if (view === "verify") {
      state.expiryState = null;
      ticker = every(tick, 1000);
      tick();
      if (state.view !== view) return; // tick found the reservation already over and moved on
    }
    if (o.focus !== false) (ui.inputs[o.focusKey] ?? ui.focus ?? ui.title)?.focus();
  }

  function stopTicker() {
    if (ticker != null) stopEvery(ticker);
    ticker = null;
  }

  function buildLoading() {
    return h("p", { class: "beta-muted", "aria-busy": "true" }, "Checking your saved access…");
  }

  function buildRegister() {
    ui.avail = h("p", { class: "status beta-avail" });
    const name = buildField("name", "Name", { type: "text", autocomplete: "name", maxlength: String(NAME_MAX) }, state.name);
    const email = buildField("email", "Email", { type: "email", autocomplete: "email", spellcheck: "false" }, state.email);
    ui.submit = h("button", { type: "submit", class: "btn btn-primary" }, "Send code");
    ui.focus = ui.inputs.name;
    return buildForm(
      submitRegister,
      buildTitle("Register for the beta"),
      ui.avail,
      name,
      email,
      buildErrorSlot(),
      h("div", { class: "beta-actions" }, ui.submit),
      h("p", { class: "beta-aside" }, "Already hold a place? ", linkButton("Get a sign-in code", () => goRestore())),
    );
  }

  function buildFull() {
    const capacity = state.status?.capacity ?? FALLBACK_CAPACITY;
    return h(
      "div",
      { class: "beta-form" },
      buildTitle(`All ${capacity} places are taken`),
      h("p", {}, "Registration is closed for now. Places held by people who do not confirm are released within 30 minutes, and this page shows them as open again."),
      buildErrorSlot(),
      h("p", { class: "beta-aside" }, "Already hold a place? ", linkButton("Get a sign-in code", () => goRestore())),
    );
  }

  function buildRestore() {
    const email = buildField("email", "Email", { type: "email", autocomplete: "email", spellcheck: "false" }, state.email);
    ui.submit = h("button", { type: "submit", class: "btn btn-primary" }, "Send code");
    ui.focus = ui.inputs.email;
    return buildForm(
      submitRestore,
      buildTitle("Get a sign-in code"),
      h("p", {}, "Enter the email you registered with. If it holds a place, we send a 6-digit code to it."),
      email,
      buildErrorSlot(),
      h(
        "div",
        { class: "beta-actions" },
        ui.submit,
        actionButton("Back", { onclick: () => goRegister() }),
      ),
    );
  }

  function buildVerify() {
    const f = state.flow;
    const email = h("strong", { class: "beta-email" }, f.email);
    const sent = f.mode === "restore"
      ? h("p", {}, "If ", email, " holds a place, we sent a 6-digit code to it.")
      : h("p", {}, "We sent a 6-digit code to ", email, ".");
    const code = buildField("code", "6-digit code", {
      type: "text",
      inputmode: "numeric",
      autocomplete: "one-time-code",
      pattern: "\\d{6}",
      maxlength: "6",
    });
    code.querySelector("input").addEventListener("input", (event) => {
      const clean = event.target.value.replace(/\D/g, "");
      if (clean !== event.target.value) event.target.value = clean;
    });
    ui.submit = h("button", { type: "submit", class: "btn btn-primary" }, "Confirm");
    ui.resend = actionButton("Resend code", { onclick: submitResend });
    ui.expiry = h("p", { class: "beta-timer" });
    ui.hold = parseTime(f.hold_expires_at) != null ? h("p", { class: "beta-timer" }) : null;
    ui.focus = ui.inputs.code;
    return buildForm(
      submitVerify,
      buildTitle(f.mode === "restore" ? "Enter your sign-in code" : "Confirm your email"),
      sent,
      ui.expiry,
      ui.hold,
      code,
      buildErrorSlot(),
      h("div", { class: "beta-actions" }, ui.submit, ui.resend),
      h("p", { class: "beta-aside" }, linkButton("Use a different email", leaveVerify)),
    );
  }

  function buildSuccess() {
    const a = state.access;
    const p = a.participant ?? {};
    const capacity = a.capacity ?? FALLBACK_CAPACITY;
    const restored = a.alreadyRegistered || a.restored;
    const place = h("span", { class: "mono" }, `${p.slot_no} of ${capacity}`);
    const lead = a.alreadyRegistered
      ? h("p", {}, "This address already held a place, so access is restored in this browser. You hold place ", place, ".")
      : h("p", {}, a.restored ? "This browser has access to place " : "Your email is confirmed. You hold place ", place, ".");
    const noteId = `${uid}-install-note`;
    ui.download = h("button", { type: "button", class: "btn btn-primary", onclick: download, "aria-describedby": noteId }, "Download for Windows");
    ui.installNote = h("p", { class: "beta-muted", id: noteId });
    ui.installerStatus = h("p", { class: "beta-muted" });
    ui.facts = h("dl", { class: "beta-facts" });
    ui.hashCommand = h("code", { class: "mono beta-command" });
    ui.keep = h("div", { class: "beta-keep" });
    const who = p.name || p.email
      ? h("p", { class: "beta-muted" }, "Registered as ", h("span", { class: "beta-email" }, [p.name, p.email ? `(${p.email})` : ""].filter(Boolean).join(" ")), ".")
      : null;
    const view = h(
      "div",
      { class: "beta-form" },
      buildTitle(restored ? "Access restored" : "Email confirmed"),
      lead,
      who,
      buildErrorSlot(),
      h("div", { class: "beta-actions" }, ui.download),
      ui.installNote,
      h(
        "div",
        { class: "beta-installer", role: "group", "aria-label": "Windows installer" },
        ui.installerStatus,
        ui.facts,
      ),
      ui.keep,
      h(
        "p",
        {},
        "The installer is unsigned, so Windows SmartScreen may stop it. Compare its SHA-256 first, in PowerShell: ",
        ui.hashCommand,
        ". If it matches, choose More info, then Run anyway.",
      ),
      h(
        "p",
        {},
        "On first start, Cortex offers to install Claude Code, Codex and OpenCode. All three are optional integrations. Installing one does not give you an account, a subscription or API credits; each signs in with its own login.",
      ),
      h("p", {}, h("a", { href: INSTALL_DOCS, class: "beta-doc-link" }, "Installation and troubleshooting")),
    );
    renderInstaller();
    renderKeep();
    return view;
  }

  // The visitor's choice about keeping access in this browser. Nothing is stored until "Keep in this browser" is chosen.
  function renderKeep() {
    const a = state.access;
    if (!a || !ui.keep) return;
    const keep = actionButton("Keep in this browser", { onclick: keepAccess });
    if (a.decision === "kept") {
      ui.keep.replaceChildren(
        h("p", { class: "beta-muted" }, "This browser keeps your access, so you can come back without a new code."),
        h("p", { class: "beta-aside" }, linkButton("Forget this browser", forgetAccess)),
      );
    } else if (a.decision === "declined") {
      ui.keep.replaceChildren(
        h("p", { class: "beta-muted" }, "This browser does not keep your access."),
        h("div", { class: "beta-actions" }, keep),
      );
    } else {
      ui.keep.replaceChildren(
        h("p", { class: "beta-muted" }, "Keep your access in this browser? It lets you come back to the download without a new code. Nothing is stored unless you choose to keep it."),
        h("div", { class: "beta-actions" }, keep, actionButton("Not now", { onclick: declineAccess })),
      );
    }
  }

  function keepAccess() {
    const a = state.access;
    if (!a || state.token == null) return;
    a.saved = local.set(TOKEN_KEY, state.token);
    a.decision = a.saved ? "kept" : "declined";
    afterChoice();
  }

  function declineAccess() {
    if (!state.access) return;
    state.access.saved = false;
    state.access.decision = "declined";
    afterChoice();
  }

  // Removes only this tab's token from the browser; the access stays usable on this page until it is left.
  function forgetAccess() {
    const a = state.access;
    if (!a) return;
    if (state.token != null && local.get(TOKEN_KEY) === state.token) local.remove(TOKEN_KEY);
    a.saved = false;
    a.decision = "declined";
    afterChoice();
  }

  function afterChoice() {
    renderKeep();
    renderInstaller();
    ui.title?.focus();
  }

  // Fills the installer part of the success view from state.access, in place, so focus and the button stay put.
  function renderInstaller() {
    const a = state.access;
    if (!a || !ui.facts) return;
    const installer = a.installerState === "ok" ? a.installer : null;
    const failed = a.installerState === "error";
    // When the details could not be loaded, the download stays possible if verification reported an installer.
    const canDownload = installer != null || (failed && a.installerAvailable);
    if (!ui.download.hasAttribute("aria-busy")) ui.download.disabled = !canDownload;

    const declined = a.decision === "declined";
    const note = a.installerState === "ok" && !installer
      ? declined ? MSG.notPublishedUnsaved : MSG.notPublished
      : declined ? MSG.notSaved : "";
    ui.installNote.textContent = note;
    ui.installNote.hidden = !note;

    if (a.installerState === "loading") {
      ui.installerStatus.replaceChildren(MSG.installerLoading);
      ui.installerStatus.setAttribute("aria-busy", "true");
      ui.installerStatus.hidden = false;
    } else if (failed) {
      ui.installerStatus.replaceChildren(linkButton("Load the installer details again", retryInstaller));
      ui.installerStatus.removeAttribute("aria-busy");
      ui.installerStatus.hidden = false;
    } else {
      ui.installerStatus.replaceChildren();
      ui.installerStatus.removeAttribute("aria-busy");
      ui.installerStatus.hidden = true;
    }

    const row = (label, ...value) => [h("dt", {}, label), h("dd", {}, ...value)];
    const rows = [];
    if (installer) rows.push(row("Version", h("span", { class: "mono" }, installer.version)));
    rows.push(row("Architecture", "x64"));
    rows.push(row("Requirements", REQUIREMENTS, " The setup installs the WebView2 runtime if it is missing, which needs an internet connection."));
    if (installer) {
      const bytes = `${BYTES.format(installer.size)} bytes`;
      rows.push(row("Size", h("span", { title: bytes }, mib(installer.size)), h("span", { class: "sr-only" }, ` (${bytes})`)));
      const hash = h("code", { class: "mono beta-hash" }, installer.sha256);
      rows.push(row("SHA-256", h("span", { class: "beta-hash-row" }, hash, copyButton(installer.sha256, hash))));
    }
    ui.facts.replaceChildren(...rows.flat());
    ui.hashCommand.textContent = `Get-FileHash .\\${installer ? installer.fileName : "<file>"} -Algorithm SHA256`;
  }

  function copyButton(sha256, hashEl) {
    const clip = clipboard();
    if (!clip) return null; // no Clipboard API: the hash stays selectable (one click selects all of it)
    const label = h("span", {}, "Copy");
    const button = h("button", { type: "button", class: "btn btn-sm beta-copy" }, label, h("span", { class: "sr-only" }, " SHA-256"));
    button.addEventListener("click", async () => {
      try {
        await clip.writeText(sha256);
        label.textContent = "Copied";
        setNotice(MSG.copied);
        later(() => {
          label.textContent = "Copy";
        }, COPIED_MS);
      } catch {
        selectText(hashEl);
        setNotice(MSG.copyFailed);
      }
    });
    return button;
  }

  function selectText(el) {
    try {
      const selection = doc.defaultView?.getSelection?.();
      if (!selection || typeof doc.createRange !== "function") return;
      const range = doc.createRange();
      range.selectNodeContents(el);
      selection.removeAllRanges();
      selection.addRange(range);
    } catch {
      // selection unavailable: the hash is still on screen to copy by hand
    }
  }

  // ---- availability ----

  function updateAvailability() {
    const el = ui.avail;
    if (!el) return;
    if (state.statusState === "loading") {
      el.className = "status beta-avail";
      el.textContent = "Checking availability…";
    } else if (state.statusState === "error" || !state.status) {
      el.className = "status status-limit beta-avail";
      el.textContent = "Availability unavailable";
    } else {
      const { available, capacity, held } = state.status;
      el.className = `status beta-avail${available > 0 ? " status-available" : ""}`;
      el.textContent = `${available} of ${capacity} places open${held > 0 ? `, ${held} held while people confirm` : ""}`;
    }
  }

  function refreshStatus({ allowSwitch = false } = {}) {
    if (statusPending) return statusPending;
    statusPending = (async () => {
      const res = await request("GET", "/status");
      statusPending = null;
      if (destroyed) return;
      const d = res.data;
      if (res.ok && Number.isFinite(d?.capacity) && Number.isFinite(d?.available)) {
        state.status = {
          capacity: d.capacity,
          occupied: Number.isFinite(d.occupied) ? d.occupied : null,
          held: Number.isFinite(d.held) ? d.held : 0,
          available: d.available,
        };
        state.statusState = "ok";
        state.lastAvailable = d.available;
      } else {
        state.status = null;
        state.statusState = "error";
      }
      updateAvailability();
      if (allowSwitch && !state.busy && state.status) {
        if (state.view === "register" && state.status.available === 0) {
          show("full", { focus: false, notice: `All ${state.status.capacity} places are now taken.` });
        } else if (state.view === "full" && state.status.available > 0) {
          show("register", { focus: false, notice: "A place is open again." });
        }
      }
    })();
    return statusPending;
  }

  // ---- transitions ----

  function goRegister(o = {}) {
    if (state.status?.available === 0) show("full", o);
    else show("register", o);
    return refreshStatus({ allowSwitch: true });
  }

  function goRestore(o = {}) {
    show("restore", { focusKey: "email", ...o });
  }

  function enterVerify(mode, ident, data) {
    state.name = ident.name ?? state.name;
    state.email = (typeof data.email === "string" && data.email) || ident.email;
    state.flow = {
      mode,
      name: state.name,
      email: state.email,
      code_expires_at: data.code_expires_at ?? null,
      resend_at: data.resend_at ?? null,
      hold_expires_at: data.hold_expires_at ?? null,
      skew: skewFrom(data),
    };
    saveFlow();
    show("verify");
  }

  function leaveVerify() {
    const mode = state.flow?.mode;
    if (state.flow) {
      state.name = state.flow.name || state.name;
      state.email = state.flow.email || state.email;
    }
    dropFlow();
    if (mode === "restore") goRestore();
    else {
      show(state.status?.available === 0 ? "full" : "register", { focusKey: "email" });
      refreshStatus({ allowSwitch: true });
    }
  }

  // Back to the register form with the fields prefilled; `o.error` replaces the default reservation-expired message.
  function reservationExpired(o = {}) {
    if (state.flow) {
      state.name = state.flow.name || state.name;
      state.email = state.flow.email || state.email;
    }
    dropFlow();
    return goRegister({ error: MSG.reservationExpired, ...o });
  }

  // A registration holds its place only until the code expires (extended by each resend): after that Resend can only fail.
  function reservationLapsed(f, t = serverNow(f)) {
    if (f.mode !== "register") return false;
    const end = parseTime(f.hold_expires_at) ?? parseTime(f.code_expires_at);
    return end != null && end <= t;
  }

  // ---- actions ----

  async function submitRegister() {
    const name = ui.inputs.name.value.trim();
    const email = ui.inputs.email.value.trim();
    state.name = name;
    state.email = email;
    const nameError = name.length < 1 || name.length > NAME_MAX ? MSG.invalidName : "";
    const emailError = EMAIL_RE.test(email) && email.length <= 254 ? "" : MSG.invalidEmail;
    clearFieldError("name");
    clearFieldError("email");
    setError("");
    if (nameError) setFieldError("name", nameError);
    if (emailError) setFieldError("email", emailError);
    if (nameError || emailError) {
      (nameError ? ui.inputs.name : ui.inputs.email).focus();
      return;
    }
    await busy(ui.submit, "Sending code…", async () => {
      const res = await request("POST", "/register", { name, email });
      if (res.ok) {
        enterVerify("register", { name, email }, res.data);
        refreshStatus();
      } else if (isFullError(res)) {
        const conflict = state.lastAvailable != null && state.lastAvailable > 0;
        state.lastAvailable = 0;
        if (state.status) state.status = { ...state.status, available: 0 };
        show("full", { error: conflict ? MSG.conflict : "" });
        refreshStatus();
      } else {
        reportError(res, "register");
      }
    });
  }

  async function submitRestore() {
    const email = ui.inputs.email.value.trim();
    state.email = email;
    clearFieldError("email");
    setError("");
    if (!EMAIL_RE.test(email) || email.length > 254) {
      setFieldError("email", MSG.invalidEmail);
      ui.inputs.email.focus();
      return;
    }
    await busy(ui.submit, "Sending code…", async () => {
      const res = await request("POST", "/restore", { email });
      if (res.ok) enterVerify("restore", { email }, res.data);
      else reportError(res, "restore");
    });
  }

  async function submitVerify() {
    const f = state.flow;
    const code = ui.inputs.code.value.trim();
    setError("");
    clearFieldError("code");
    if (!CODE_RE.test(code)) {
      setFieldError("code", MSG.invalidCode);
      ui.inputs.code.focus();
      return;
    }
    await busy(ui.submit, "Confirming…", async () => {
      const res = await request("POST", "/verify", { email: f.email, code });
      if (res.ok && typeof res.data.access_token === "string" && res.data.participant) {
        completeVerified(res.data); // confirmed by the server: complete even if the visitor moved on meanwhile
        return;
      }
      if (state.flow !== f) return; // the visitor left this flow while the request was in flight
      if (res.ok) {
        reportError({ network: false, status: 500, data: null, ok: false }, "verify");
      } else if (isExpiredError(res)) {
        reservationExpired();
      } else {
        reportError(res, "verify");
      }
    });
  }

  function completeVerified(data) {
    state.token = data.access_token;
    // Access is kept in this browser only when the visitor chooses so; a token kept for an earlier visit is removed here.
    local.remove(TOKEN_KEY);
    dropFlow();
    state.access = {
      participant: data.participant,
      capacity: data.capacity,
      installerAvailable: data.installer_available === true,
      installer: null,
      installerState: "loading",
      alreadyRegistered: data.already_registered === true,
      restored: false,
      saved: false,
      decision: "pending", // pending | kept | declined: the visitor's choice about keeping access in this browser
    };
    show("success");
    refreshStatus();
    loadInstaller();
  }

  // The installer's version, size and SHA-256 come with /access (verify does not carry them).
  function loadInstaller() {
    const a = state.access;
    if (installerPending || !a || state.token == null) return installerPending;
    const token = state.token;
    a.installerState = "loading";
    renderInstaller();
    installerPending = (async () => {
      const res = await request("POST", "/access", { token });
      installerPending = null;
      if (destroyed || state.access !== a) return;
      if (res.ok) {
        a.installer = readInstaller(res.data.installer);
        a.installerAvailable = res.data.installer_available === true;
        a.installerState = "ok";
        renderInstaller();
      } else if (isUnauthorized(res)) {
        forgetToken();
        goRestore({ notice: MSG.accessLost });
      } else {
        a.installerState = "error";
        renderInstaller();
        setError(MSG.installerCheckFailed);
      }
    })();
    return installerPending;
  }

  function retryInstaller() {
    if (state.busy) return;
    setError("");
    loadInstaller();
    ui.title?.focus(); // the retry link is replaced by the loading line
  }

  async function submitResend() {
    const f = state.flow;
    if (!f) return;
    await busy(ui.resend, "Sending code…", async () => {
      setError("");
      clearFieldError("code");
      const res = await request("POST", "/resend", { email: f.email });
      if (state.flow !== f) return; // the visitor left this flow while the request was in flight
      if (res.ok) {
        f.code_expires_at = res.data.code_expires_at ?? null;
        f.resend_at = res.data.resend_at ?? null;
        if (res.data.hold_expires_at) f.hold_expires_at = res.data.hold_expires_at;
        if (res.data.server_time) f.skew = skewFrom(res.data);
        saveFlow();
        show("verify", {
          notice: f.mode === "restore"
            ? `If ${f.email} holds a place, a new code is on its way.`
            : `A new code was sent to ${f.email}.`,
        });
      } else if (isExpiredError(res)) {
        reservationExpired();
      } else if (res.data?.error === "email_delivery_failed") {
        if (res.data.released === true && f.mode === "register") {
          reservationExpired({ error: MSG.deliveryReleased });
        } else {
          // The place is kept but the earlier code was replaced: Resend stays off for the cooldown.
          f.resend_at = new Date(serverNow(f) + RESEND_COOLDOWN_MS).toISOString();
          saveFlow();
          setError(MSG.deliveryResend);
        }
      } else {
        if (res.data?.error === "cooldown" && Number(res.data.retry_after) > 0) {
          f.resend_at = new Date(serverNow(f) + Number(res.data.retry_after) * 1000).toISOString();
          saveFlow();
        }
        reportError(res, "resend");
      }
    });
  }

  async function download() {
    await busy(ui.download, "Preparing download…", async () => {
      setError("");
      const res = await request("POST", "/download", { token: state.token });
      if (res.ok) {
        // The answer describes the file being signed; it replaces details that were missing or are now outdated.
        const installer = readInstaller(res.data.installer);
        if (installer && state.access) {
          state.access.installer = installer;
          state.access.installerState = "ok";
          renderInstaller();
        }
        const url = res.data.url;
        if (typeof url === "string" && url.startsWith("https://")) {
          setNotice("The download is starting.");
          navigate(url);
        } else {
          setError(MSG.badLink);
        }
      } else if (isUnauthorized(res)) {
        forgetToken();
        goRestore({ notice: MSG.accessLost });
      } else if (res.data?.error === "installer_not_available") {
        state.access.installerAvailable = false;
        state.access.installer = null;
        state.access.installerState = "ok";
        show("success", { notice: state.access.decision === "declined" ? MSG.notPublishedUnsaved : MSG.notPublished });
      } else {
        reportError(res, "download");
      }
    });
    // busy() re-enables the button; whether it may be enabled depends on what is known about the installer now.
    if (state.view === "success") renderInstaller();
  }

  // ---- countdowns ----

  function tick() {
    const f = state.flow;
    if (state.view !== "verify" || !f) return;
    const t = serverNow(f);
    if (reservationLapsed(f, t)) {
      reservationExpired();
      return;
    }
    const expires = parseTime(f.code_expires_at);
    if (ui.expiry) {
      if (expires == null) {
        ui.expiry.textContent = "";
      } else if (expires > t) {
        ui.expiry.textContent = `Code expires in ${mmss(expires - t)}.`;
        state.expiryState = "live";
      } else {
        ui.expiry.textContent = MSG.codeExpired;
        if (state.expiryState === "live") setNotice(MSG.codeExpired);
        state.expiryState = "expired";
      }
    }
    const holdUntil = parseTime(f.hold_expires_at);
    if (ui.hold && holdUntil != null) {
      ui.hold.textContent = holdUntil > t
        ? `Your place is held until ${clockTime(holdUntil - (t - now()))}.`
        : "The hold on your place has ended.";
    }
    if (ui.resend && !ui.resend.hasAttribute("aria-busy")) {
      const at = parseTime(f.resend_at);
      const wait = at != null ? at - t : 0;
      ui.resend.disabled = wait > 0;
      ui.resend.textContent = wait > 0 ? `Resend code in ${mmss(wait)}` : "Resend code";
    }
  }

  // ---- lifecycle ----

  function onVisibility() {
    if (doc.visibilityState === "visible" && (state.view === "register" || state.view === "full")) {
      refreshStatus({ allowSwitch: true });
    }
  }

  async function start() {
    root.replaceChildren(notice, host);
    doc.addEventListener("visibilitychange", onVisibility);
    poller = every(() => {
      if (destroyed || doc.visibilityState === "hidden") return;
      if (state.view === "register" || state.view === "full") refreshStatus({ allowSwitch: true });
    }, POLL_MS);

    let bootNotice = "";
    const token = local.get(TOKEN_KEY);
    if (token) {
      state.token = token;
      show("loading", { focus: false });
      const res = await request("POST", "/access", { token });
      if (destroyed) return;
      if (res.ok && res.data.participant) {
        state.access = {
          participant: res.data.participant,
          capacity: res.data.capacity,
          installerAvailable: res.data.installer_available === true,
          installer: readInstaller(res.data.installer),
          installerState: "ok",
          alreadyRegistered: false,
          restored: true,
          saved: true,
          decision: "kept",
        };
        show("success", { focus: false });
        return;
      }
      if (isUnauthorized(res)) {
        forgetToken();
        goRestore({ focus: false, notice: MSG.accessLost });
        return;
      }
      bootNotice = MSG.accessCheckFailed;
    }

    const flow = readFlow();
    if (flow) {
      state.flow = flow;
      state.name = flow.name;
      state.email = flow.email;
      if (reservationLapsed(flow)) {
        await reservationExpired({ focus: false, notice: bootNotice });
        return;
      }
      show("verify", { focus: false, notice: bootNotice });
      return;
    }
    await goRegister({ focus: false, notice: bootNotice });
  }

  function destroy() {
    destroyed = true;
    stopTicker();
    if (poller != null) stopEvery(poller);
    poller = null;
    doc.removeEventListener("visibilitychange", onVisibility);
  }

  return { start, destroy };
}

// Floating "Apply now" link to the beta form. It shows from the top of the page while registration is open (the
// form's register view) and steps aside once the beta section itself is on screen.
export function createApplyButton({ doc = document, section, observe } = {}) {
  const link = doc.createElement("a");
  link.className = "beta-cta";
  link.href = "#beta";
  const action = doc.createElement("span");
  action.className = "beta-cta-action";
  action.textContent = "Apply now:";
  const label = doc.createElement("span");
  label.className = "beta-cta-label";
  label.textContent = "Beta tester";
  link.append(action, " ", label);
  // Scroll here rather than through the fragment: the browser's own fragment navigation runs after this handler and
  // would move focus to the body. The page's CSS decides smooth or instant (reduced motion) scrolling.
  link.addEventListener("click", (event) => {
    const target = doc.getElementById("beta");
    if (!target || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    target.scrollIntoView?.({ block: "start" });
    try {
      doc.defaultView?.history.pushState(null, "", "#beta");
    } catch {
      // history unavailable (sandboxed frame): the scroll already happened
    }
    doc.getElementById("beta-title")?.focus({ preventScroll: true });
  });
  doc.body.append(link);

  // IntersectionObserver reports the section right after observe(); without it the button only follows the view.
  const state = { view: null, sectionOnScreen: false };
  const update = () => {
    link.classList.toggle("is-shown", state.view === "register" && !state.sectionOnScreen);
  };
  const watch =
    observe ??
    ((el, onChange) => {
      if (typeof IntersectionObserver !== "function") return;
      new IntersectionObserver((entries) => onChange(entries.some((e) => e.isIntersecting)), { threshold: 0 }).observe(el);
    });
  if (section) watch(section, (on) => ((state.sectionOnScreen = on), update()));
  update();

  return {
    element: link,
    setView(view) {
      state.view = view;
      update();
    },
  };
}

// Called by main.js: wires the real page.
export function init() {
  const root = document.getElementById("beta-app");
  if (!root) return null;
  const apply = createApplyButton({ section: document.getElementById("beta") });
  const beta = createBeta({
    root,
    apiBase: import.meta.env?.VITE_BETA_API_URL || DEFAULT_API,
    onView: (view) => apply.setView(view),
  });
  beta.start();
  return beta;
}

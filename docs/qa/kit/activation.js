(async () => {
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const input = document.querySelector("input");
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
  const out = {};
  setter.call(input, "abc");
  input.dispatchEvent(new Event("input", { bubbles: true }));
  [...document.querySelectorAll("button")].find((b) => b.innerText.trim() === "Activate").click();
  await sleep(400);
  out.format_error = document.body.innerText.split("\n").filter((l) => l && !/Activate Cortex|Cortex is in beta|Activation code|^Activate$/.test(l));
  out.input_aria = { invalid: input.getAttribute("aria-invalid"), describedby: input.getAttribute("aria-describedby") };
  // Gate check: store a made-up, well-formed code straight through the host command (no server call).
  try {
    await window.__TAURI_INTERNALS__.invoke("store_beta_access_token", { token: "A".repeat(43) });
    out.store_fake = "accepted";
  } catch (e) {
    out.store_fake = "refused: " + JSON.stringify(e).slice(0, 200);
  }
  out.stored = await window.__TAURI_INTERNALS__.invoke("beta_access_token").catch((e) => "err " + JSON.stringify(e));
  return out;
})()

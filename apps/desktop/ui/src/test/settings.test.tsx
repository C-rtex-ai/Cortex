import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { FakeCore, errorDto } from "./fakeCore";
import { ROUTER_POLL_MS } from "../state/SettingsProvider";
import { openPage, renderApp } from "./renderApp";

/** What each page shows once the Core answered: the tests act on it right after. */
const LOADED = {
  General: () => screen.findByRole("checkbox", { name: "Task failed" }),
  Models: () => screen.findByRole("option", { name: "opus" }),
  Account: () => screen.findByRole("region", { name: "My Account" }),
};

async function openSettings(core: FakeCore, page: keyof typeof LOADED = "General") {
  const rendered = await renderApp(core);
  await openPage(rendered.user, page);
  await screen.findByRole("heading", { level: 1, name: page });
  await LOADED[page]();
  return rendered;
}

/** The permissions sit in Control now (WIT-61), beside the requests they decide. */
async function openPermissions(core: FakeCore) {
  const rendered = await renderApp(core);
  await openPage(rendered.user, "Control");
  await screen.findByRole("checkbox", { name: /Let Cortex pick the model/ });
  return rendered;
}

function section(name: string) {
  return within(screen.getByRole("region", { name }));
}

/** The headings of the sections on screen. */
function sections(): string[] {
  return screen
    .getAllByRole("region")
    .filter((region) => within(region).queryAllByRole("heading", { level: 1 }).length === 0)
    .map((region) => within(region).queryAllByRole("heading", { level: 2 })[0]?.textContent ?? "")
    .filter(Boolean);
}

describe("Settings pages", () => {
  it("splits Settings into General, Account and Models, and puts the permissions in Control, each section once", async () => {
    const { user } = await openSettings(new FakeCore());

    expect(screen.getByRole("dialog", { name: "Settings" })).toBeInTheDocument();
    // Startup, the default workspace folder and Diagnostics went in the redesign; Getting started is in Help.
    expect(sections()).toEqual(["Appearance", "Agent card size", "Notifications"]);
    expect(section("Appearance").getByRole("radiogroup", { name: "Theme" })).toBeInTheDocument();

    await openPage(user, "Account");
    await LOADED.Account();
    expect(sections()).toEqual(["My Account"]);
    expect(await section("My Account").findByText("Not signed in.")).toBeInTheDocument();
    expect(section("My Account").getByRole("button", { name: "Sign in with Google" })).toBeInTheDocument();
    expect(section("My Account").getByRole("button", { name: "Sign in with GitHub" })).toBeInTheDocument();

    await openPage(user, "Models");
    await LOADED.Models();
    expect(sections()).toEqual(["Model router", "Default Model"]);
  });

  it("shows the permissions in Control", async () => {
    await openPermissions(new FakeCore());
    expect(screen.getByRole("region", { name: "Automatic Decisions" })).toBeInTheDocument();
    expect(screen.getByRole("region", { name: "YOLO mode" })).toBeInTheDocument();
  });

  it("turns Automatic Decisions on in Control, and Models shows the router's state", async () => {
    const core = new FakeCore();
    core.settings.router = { name: "KEV-4B", state: "starting", detail: "kev.serve is loading" };
    const { user } = await openPermissions(core);
    const automatic = section("Automatic Decisions");

    // Safe requests are allowed whatever this switch says (WIT-61): it only picks models.
    expect(automatic.getByText(/Safe requests .* are always allowed; risky ones ask you\./)).toBeInTheDocument();
    await user.click(automatic.getByRole("checkbox"));

    expect(core.callsTo("updateSettings")).toEqual([[true, "sonnet"]]);
    await waitFor(() => expect(automatic.getByRole("checkbox")).toBeChecked());

    await openPage(user, "Models");
    const router = section("Model router");
    expect(router.getByText("KEV-4B")).toBeInTheDocument();
    expect(router.getByText("Starting")).toBeInTheDocument();
    expect(router.getByText(/while Automatic Decisions is on/)).toBeInTheDocument();
  });

  it("reads the router's state again while it starts, and stops once it is ready", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    try {
      const core = new FakeCore();
      core.settings.router = { name: "KEV-4B", state: "starting", detail: "kev.serve is loading" };
      await openSettings(core, "Models");
      const router = section("Model router");
      expect(router.getByText("Starting")).toBeInTheDocument();

      core.settings.router = { name: "KEV-4B", state: "ready", detail: null };
      await act(async () => {
        vi.advanceTimersByTime(ROUTER_POLL_MS);
      });
      await waitFor(() => expect(router.getByText("Ready")).toBeInTheDocument());

      const reads = core.callsTo("getSettings").length;
      await act(async () => {
        vi.advanceTimersByTime(ROUTER_POLL_MS * 3);
      });
      expect(core.callsTo("getSettings")).toHaveLength(reads);
    } finally {
      vi.useRealTimers();
    }
  });

  it("offers only the registry's models as the Default Model, apart from the per-task choice", async () => {
    const core = new FakeCore();
    const { user } = await openSettings(core, "Models");
    const model = section("Default Model");

    const select = model.getByRole("combobox", { name: "Model" });
    expect(within(select).getAllByRole("option").map((option) => option.textContent)).toEqual([
      "sonnet",
      "opus",
      "haiku",
      "fable",
    ]);
    expect(model.getByText("Used when no task names a model and the router cannot decide.")).toBeInTheDocument();
    await user.selectOptions(select, "opus");

    expect(core.callsTo("updateSettings")).toEqual([[false, "opus"]]);
    await waitFor(() => expect(select).toHaveValue("opus"));
  });

  it("shows why a save failed and keeps what was there", async () => {
    const core = new FakeCore();
    core.updateSettings = async () => {
      throw errorDto("settings.invalid", "The default model is not one the runtimes offer");
    };
    const { user } = await openPermissions(core);

    await user.click(section("Automatic Decisions").getByRole("checkbox"));

    expect(await screen.findByText("The default model is not one the runtimes offer")).toBeInTheDocument();
    expect(section("Automatic Decisions").getByRole("checkbox")).not.toBeChecked();
  });

  it("saves each notification as a preference", async () => {
    const core = new FakeCore();
    const { user } = await openSettings(core);

    await user.click(section("Notifications").getByRole("checkbox", { name: "Task failed" }));
    await waitFor(() => expect(core.preferences.notify_task_failed).toBe(false));
    expect(core.callsTo("updatePreferences").at(-1)).toEqual([
      {
        notify_task_completed: true,
        notify_task_failed: false,
        notify_approval_required: true,
        default_workspace: null,
        card_width: 320,
        card_height: 300,
        launch_at_sign_in: false,
      },
    ]);
  });

  // QUAL-005: a change says it went through; a size out of range says why Save waits.
  it("says Saved after a change and explains a card size it cannot save", async () => {
    const core = new FakeCore();
    const { user } = await openSettings(core);

    await user.click(section("Notifications").getByRole("checkbox", { name: "Task failed" }));
    expect(await screen.findByText("Saved")).toBeInTheDocument();

    const cards = section("Agent card size");
    const width = cards.getByRole("spinbutton", { name: "Width" });
    await user.clear(width);
    await user.type(width, "100");
    expect(cards.getByRole("alert")).toHaveTextContent(/Use a width from \d+ to \d+ and a height/);
    await user.clear(width);
    await user.type(width, "400");
    expect(cards.queryByRole("alert")).toBeNull();
  });

  it("saves the Agent card size, refuses one out of range, and goes back to the default", async () => {
    const core = new FakeCore();
    const { user } = await openSettings(core);
    const cards = section("Agent card size");
    const save = cards.getByRole("button", { name: "Save" });
    expect(save).toBeDisabled();

    const width = cards.getByRole("spinbutton", { name: "Width" });
    await user.clear(width);
    await user.type(width, "100");
    expect(save).toBeDisabled();

    await user.clear(width);
    await user.type(width, "400");
    await user.click(save);

    await waitFor(() => expect(core.preferences.card_width).toBe(400));
    expect(core.callsTo("updatePreferences").at(-1)).toEqual([
      expect.objectContaining({ card_width: 400, card_height: 300 }),
    ]);

    await user.click(cards.getByRole("button", { name: "Use the default" }));
    await waitFor(() => expect(core.preferences.card_width).toBe(320));
    expect(cards.getByRole("spinbutton", { name: "Width" })).toHaveValue(320);
  });
});

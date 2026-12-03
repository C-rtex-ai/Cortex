import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { FakeCore, errorDto } from "./fakeCore";
import { ROUTER_POLL_MS } from "../state/SettingsProvider";
import { openPage, renderApp } from "./renderApp";

/** What each page shows once the Core answered: the tests act on it right after. */
const LOADED = {
  General: () => screen.findByRole("checkbox", { name: "Task failed" }),
  Permissions: () => screen.findByRole("checkbox", { name: /Let Cortex decide/ }),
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

function section(name: string) {
  return within(screen.getByRole("region", { name }));
}

/** The headings of the sections on screen. */
function sections(): string[] {
  return screen.getAllByRole("region").map((region) => within(region).getAllByRole("heading")[0].textContent ?? "");
}

describe("Settings pages", () => {
  it("splits the old Settings screen into General, Account, Models and Control › Permissions, each section once", async () => {
    const { user } = await openSettings(new FakeCore());

    const area = within(screen.getByRole("navigation", { name: "Primary" }));
    expect(area.getByRole("button", { name: "Settings" })).toHaveAttribute("aria-current", "true");
    expect(sections()).toEqual([
      "Getting started",
      "Appearance",
      "Agent card size",
      "Notifications",
      "Startup",
      "Default workspace folder",
      "Diagnostics",
    ]);
    expect(section("Appearance").getByText("Cortex Dark")).toBeInTheDocument();
    expect(section("Appearance").getByRole("button", { name: "Change theme" })).toBeInTheDocument();

    await openPage(user, "Account");
    await LOADED.Account();
    expect(sections()).toEqual(["My Account"]);
    expect(await section("My Account").findByText("Not signed in.")).toBeInTheDocument();
    expect(section("My Account").getByRole("button", { name: "Sign in with Google" })).toBeInTheDocument();
    expect(section("My Account").getByRole("button", { name: "Sign in with GitHub" })).toBeInTheDocument();

    await openPage(user, "Models");
    await LOADED.Models();
    expect(sections()).toEqual(["Model router", "Default Model"]);

    await openPage(user, "Permissions");
    await LOADED.Permissions();
    expect(sections()).toEqual(["Automatic Decisions", "YOLO mode"]);
    expect(area.getByRole("button", { name: "Control" })).toHaveAttribute("aria-current", "true");
  });

  it("turns Automatic Decisions on in Permissions, and Models shows the router's state", async () => {
    const core = new FakeCore();
    core.settings.router = { name: "KEV-4B", state: "starting", detail: "kev.serve is loading" };
    const { user } = await openSettings(core, "Permissions");
    const automatic = section("Automatic Decisions");

    expect(automatic.getByText(/High-risk actions always need your approval/)).toBeInTheDocument();
    await user.click(automatic.getByRole("checkbox"));

    expect(core.callsTo("updateSettings")).toEqual([[true, "sonnet"]]);
    await waitFor(() => expect(automatic.getByRole("checkbox")).toBeChecked());

    await openPage(user, "Models");
    const router = section("Model router");
    expect(router.getByText("KEV-4B")).toBeInTheDocument();
    expect(router.getByText("starting")).toBeInTheDocument();
    expect(router.getByText(/It is on now/)).toBeInTheDocument();
    // Models only reads the switch: it leads to Permissions, which is where it changes.
    await user.click(router.getByRole("button", { name: "Open Permissions" }));
    expect(await screen.findByRole("heading", { level: 1, name: "Permissions" })).toBeInTheDocument();
  });

  it("reads the router's state again while it starts, and stops once it is ready", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    try {
      const core = new FakeCore();
      core.settings.router = { name: "KEV-4B", state: "starting", detail: "kev.serve is loading" };
      await openSettings(core, "Models");
      const router = section("Model router");
      expect(router.getByText("starting")).toBeInTheDocument();

      core.settings.router = { name: "KEV-4B", state: "ready", detail: null };
      await act(async () => {
        vi.advanceTimersByTime(ROUTER_POLL_MS);
      });
      await waitFor(() => expect(router.getByText("ready")).toBeInTheDocument());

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
    expect(model.getByText(/a Task that names a model always runs on it/)).toBeInTheDocument();
    await user.selectOptions(select, "opus");

    expect(core.callsTo("updateSettings")).toEqual([[false, "opus"]]);
    await waitFor(() => expect(select).toHaveValue("opus"));
  });

  it("shows why a save failed and keeps what was there", async () => {
    const core = new FakeCore();
    core.updateSettings = async () => {
      throw errorDto("settings.invalid", "The default model is not one the runtimes offer");
    };
    const { user } = await openSettings(core, "Permissions");

    await user.click(section("Automatic Decisions").getByRole("checkbox"));

    expect(await screen.findByText("The default model is not one the runtimes offer")).toBeInTheDocument();
    expect(section("Automatic Decisions").getByRole("checkbox")).not.toBeChecked();
  });

  it("saves each notification and launch at sign-in as a preference", async () => {
    const core = new FakeCore();
    const { user } = await openSettings(core);

    await user.click(section("Notifications").getByRole("checkbox", { name: "Task failed" }));
    await waitFor(() => expect(core.preferences.notify_task_failed).toBe(false));
    await user.click(section("Startup").getByRole("checkbox", { name: /Launch Cortex/ }));

    await waitFor(() => expect(core.preferences.launch_at_sign_in).toBe(true));
    expect(core.callsTo("updatePreferences").at(-1)).toEqual([
      {
        notify_task_completed: true,
        notify_task_failed: false,
        notify_approval_required: true,
        default_workspace: null,
        card_width: 320,
        card_height: 300,
        launch_at_sign_in: true,
      },
    ]);
  });

  it("keeps a default workspace for the next start without switching, and refuses a bad one", async () => {
    const core = new FakeCore();
    const { user } = await openSettings(core);
    const workspace = section("Default workspace folder");
    const folder = workspace.getByRole("textbox", { name: "Folder" });

    await user.type(folder, "relative\\folder");
    await user.click(workspace.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("The default workspace must be an absolute path")).toBeInTheDocument();

    await user.clear(folder);
    await user.type(folder, "D:\\Cortex\\client-a");
    await user.click(workspace.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(core.preferences.default_workspace).toBe("D:\\Cortex\\client-a"));
    expect(core.callsTo("switchWorkspace")).toEqual([]);
    expect(workspace.getByText(/Saving never switches the workspace that runs now/)).toBeInTheDocument();
    // QUAL-006: a folder that does not exist yet is accepted, and said so.
    expect(await workspace.findByText(/does not exist yet: Cortex creates it the next time it starts/)).toBeInTheDocument();
    await user.click(workspace.getByRole("button", { name: "Use the default" }));
    await waitFor(() => expect(core.preferences.default_workspace).toBeNull());
    expect(workspace.queryByText(/does not exist yet/)).toBeNull();
  });

  // QUAL-005: a change says it went through; a size out of range says why Save waits.
  it("says Saved after a change and explains a card size it cannot save", async () => {
    const core = new FakeCore();
    const { user } = await openSettings(core);

    await user.click(section("Notifications").getByRole("checkbox", { name: "Task failed" }));
    expect(await screen.findByText("Saved.")).toBeInTheDocument();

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

  it("shows the paths of Diagnostics, no secret, and opens the logs folder", async () => {
    const core = new FakeCore();
    const { user } = await openSettings(core);
    const diagnostics = section("Diagnostics");

    expect(diagnostics.getByText(core.preferences.logs_dir ?? "")).toBeInTheDocument();
    expect(diagnostics.getByText(core.status.data_dir ?? "")).toBeInTheDocument();
    await user.click(diagnostics.getByRole("button", { name: "Open logs folder" }));

    expect(core.callsTo("openLogsFolder")).toEqual([[]]);
  });
});

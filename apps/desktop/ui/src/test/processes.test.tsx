import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { ProcessDto } from "../api/types";
import { FakeCore, deferred, errorDto, makeAgent, makeProcess } from "./fakeCore";
import { card, renderApp } from "./renderApp";

async function openProcesses(core: FakeCore) {
  const rendered = await renderApp(core);
  await rendered.user.click(screen.getByRole("button", { name: "Processes" }));
  await screen.findByRole("heading", { name: "Processes" });
  return rendered;
}

function table() {
  return within(screen.getByRole("table", { name: "Processes" }));
}

/** The text of the cells of each data row (the header row has column headers, not cells). */
function rows(): string[][] {
  return table()
    .getAllByRole("row")
    .map((row) => within(row).queryAllByRole("cell").map((cell) => cell.textContent ?? ""))
    .filter((cells) => cells.length > 0);
}

function pidsShown(): string[] {
  return rows().map((cells) => cells[0] ?? "");
}

async function search(user: Awaited<ReturnType<typeof renderApp>>["user"], text: string) {
  const box = screen.getByRole("textbox", { name: "Search processes" });
  await user.clear(box);
  await user.type(box, text);
}

describe("Processes screen", () => {
  it("opens from the sidebar with the columns, the search box and the count of the design", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    core.processes = [makeProcess(alpha.agent_id), makeProcess(alpha.agent_id)];
    await openProcesses(core);

    expect(screen.getByRole("button", { name: "Processes" })).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("button", { name: "Agents" })).not.toHaveAttribute("aria-current");
    expect(screen.getAllByRole("columnheader").map((header) => header.textContent)).toEqual([
      "PID",
      "PPID",
      "Command",
      "Owner",
      "Kind",
      "Started",
      "Memory",
    ]);
    expect(screen.getByRole("textbox", { name: "Search processes" })).toHaveAttribute(
      "placeholder",
      "Search processes by PID, command or owner",
    );
    expect(await screen.findByText("2 processes")).toBeInTheDocument();
    expect(screen.queryByRole("textbox", { name: "Search agents" })).toBeNull();
    expect(screen.getByRole("complementary", { name: "Agent console" })).toBeInTheDocument();
  });

  it("shows the processes the Core reports, owned by their Agent, with memory as a dash", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    const process = makeProcess(alpha.agent_id, { pid: 4242, parent_pid: 100, command: "claude.exe -p" });
    core.processes = [process];
    await openProcesses(core);

    await waitFor(() => expect(rows()).toHaveLength(1));
    const [pid, ppid, command, owner, kind, started, memory] = rows()[0] ?? [];
    expect([pid, ppid, command, owner, kind, memory]).toEqual([
      "4242",
      "100",
      "claude.exe -p",
      `alpha (${alpha.agent_id.slice(-8)})`,
      "runtime",
      "—",
    ]);
    expect(started).toMatch(/^\d{2}:\d{2}:\d{2}$/);
    expect(table().getByTitle(process.started_at)).toHaveTextContent(started ?? "");
    expect(screen.getByText("1 process")).toBeInTheDocument();
  });

  it("shows a measured memory only when the Core sends one", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    core.processes = [makeProcess(alpha.agent_id, { memory_bytes: 128 * 1024 * 1024 })];
    await openProcesses(core);

    await waitFor(() => expect(rows()[0]?.[6]).toBe("128 MB"));
    // QUAL-011: why a ready Codex agent can have no row.
    expect(screen.getByText(/Codex starts a process for each turn only/)).toBeInTheDocument();
  });

  it("falls back to the short id when the owner is not a known Agent", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    core.processes = [makeProcess("0192a000-0000-7000-8000-00000000dead")];
    await openProcesses(core);

    await waitFor(() => expect(rows()[0]?.[3]).toBe("0000dead"));
  });

  it("says there are no processes, and that none matches the filter", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await openProcesses(core);
    expect(await screen.findByText("No processes running.")).toBeInTheDocument();
    expect(screen.getByText("0 processes")).toBeInTheDocument();

    core.processes = [makeProcess(alpha.agent_id, { pid: 4242 })];
    await act(async () => core.emit("process.started", { agent_id: alpha.agent_id }));
    await waitFor(() => expect(rows()).toHaveLength(1));
    expect(screen.queryByText("No processes running.")).toBeNull();

    await search(user, "zzz");
    expect(screen.getByText("No processes match the filter.")).toBeInTheDocument();
    expect(rows()).toEqual([]);
    expect(screen.getByText("1 process")).toBeInTheDocument();
  });

  it("filters by PID, by command and by owner", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const beta = makeAgent({ display_name: "beta", state: "READY" });
    const core = new FakeCore({ agents: [alpha, beta] });
    core.processes = [
      makeProcess(alpha.agent_id, { pid: 4242, command: "claude.exe -p" }),
      makeProcess(beta.agent_id, { pid: 5151, command: "node.exe worker.js" }),
    ];
    const { user } = await openProcesses(core);
    await waitFor(() => expect(pidsShown()).toEqual(["4242", "5151"]));

    await search(user, "515");
    expect(pidsShown()).toEqual(["5151"]);
    await search(user, "CLAUDE");
    expect(pidsShown()).toEqual(["4242"]);
    await search(user, "bet");
    expect(pidsShown()).toEqual(["5151"]);
    await search(user, beta.agent_id.slice(-8));
    expect(pidsShown()).toEqual(["5151"]);
    await user.clear(screen.getByRole("textbox", { name: "Search processes" }));
    expect(pidsShown()).toEqual(["4242", "5151"]);
  });

  it("reads the Core when the screen opens, not only on events", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    core.processes = [makeProcess(alpha.agent_id, { pid: 4242 })];

    await user.click(screen.getByRole("button", { name: "Processes" }));

    await waitFor(() => expect(pidsShown()).toEqual(["4242"]));
  });

  it.each(["process.started", "process.exited", "process.crashed", "process.killed", "agent.state_changed"])(
    "refreshes on %s without polling",
    async (eventType) => {
      const alpha = makeAgent({ display_name: "alpha", state: "READY" });
      const core = new FakeCore({ agents: [alpha] });
      await openProcesses(core);
      await screen.findByText("No processes running.");
      const reads = core.callsTo("listProcesses").length;

      core.processes = [makeProcess(alpha.agent_id, { pid: 4242 })];
      await act(async () => core.emit(eventType, { agent_id: alpha.agent_id }));

      await waitFor(() => expect(pidsShown()).toEqual(["4242"]));
      expect(core.callsTo("listProcesses")).toHaveLength(reads + 1);
    },
  );

  it("drops a process from the table when the Core reports its end", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    core.processes = [makeProcess(alpha.agent_id, { pid: 4242 })];
    await openProcesses(core);
    await waitFor(() => expect(pidsShown()).toEqual(["4242"]));

    core.processes = [];
    await act(async () => core.emit("process.exited", { agent_id: alpha.agent_id }));

    await screen.findByText("No processes running.");
    expect(pidsShown()).toEqual([]);
  });

  it("ignores events that cannot change the list", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    await openProcesses(core);
    await screen.findByText("No processes running.");
    const reads = core.callsTo("listProcesses").length;

    await act(async () => core.emit("agent.created", { agent_id: alpha.agent_id }));
    await act(async () => core.emit("session.opened", { agent_id: alpha.agent_id }));

    expect(core.callsTo("listProcesses")).toHaveLength(reads);
  });

  it("never overlaps reads: events during a read coalesce into one more", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    await openProcesses(core);
    await screen.findByText("No processes running.");

    const pending: ReturnType<typeof deferred<ProcessDto[]>>[] = [];
    core.listProcesses = async () => {
      core.calls.push({ method: "listProcesses", args: [] });
      const slow = deferred<ProcessDto[]>();
      pending.push(slow);
      return slow.promise;
    };
    const reads = core.callsTo("listProcesses").length;

    await act(async () => core.emit("process.started", {}));
    await act(async () => core.emit("process.exited", {}));
    await act(async () => core.emit("agent.state_changed", {}));
    expect(core.callsTo("listProcesses")).toHaveLength(reads + 1);

    await act(async () => pending[0]?.resolve([]));
    await waitFor(() => expect(core.callsTo("listProcesses")).toHaveLength(reads + 2));
    await act(async () => pending[1]?.resolve([makeProcess(alpha.agent_id, { pid: 4242 })]));
    await waitFor(() => expect(pidsShown()).toEqual(["4242"]));
    expect(core.callsTo("listProcesses")).toHaveLength(reads + 2);
  });

  it("refreshes with the Refresh button", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await openProcesses(core);
    await screen.findByText("No processes running.");

    core.processes = [makeProcess(alpha.agent_id, { pid: 4242 })];
    await user.click(screen.getByRole("button", { name: "Refresh" }));

    await waitFor(() => expect(pidsShown()).toEqual(["4242"]));
  });

  it("shows the Core's error with its remediation, and clears it when a read works again", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    core.listProcesses = async () => {
      throw errorDto("core.unavailable", "The Core did not answer", { remediation: "Restart Cortex." });
    };
    const { user } = await openProcesses(core);

    const notice = await screen.findByRole("alert");
    expect(notice).toHaveTextContent("The Core did not answer");
    expect(notice).toHaveTextContent("Restart Cortex.");
    expect(screen.queryByText("No processes running.")).toBeNull();
    expect(within(screen.getByRole("heading", { name: "Processes" }).parentElement!).getByText("—")).toBeInTheDocument();

    core.listProcesses = FakeCore.prototype.listProcesses.bind(core);
    core.processes = [makeProcess(alpha.agent_id, { pid: 4242 })];
    await user.click(screen.getByRole("button", { name: "Refresh" }));
    await waitFor(() => expect(pidsShown()).toEqual(["4242"]));
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("keeps each screen's filter to itself and goes back to the Agents", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" }), makeAgent({ display_name: "beta" })] });
    const { user } = await renderApp(core);
    await user.type(screen.getByRole("textbox", { name: "Search agents" }), "alp");
    expect(screen.queryByRole("group", { name: "beta" })).toBeNull();

    await user.click(screen.getByRole("button", { name: "Processes" }));
    expect(screen.getByRole("textbox", { name: "Search processes" })).toHaveValue("");

    await user.click(screen.getByRole("button", { name: "Agents" }));
    expect(await screen.findByRole("heading", { name: "Agents" })).toBeInTheDocument();
    expect(screen.getByRole("textbox", { name: "Search agents" })).toHaveValue("");
    expect(card("beta")).toBeInTheDocument();
  });
});

describe("pid on the card back", () => {
  async function openBack(user: Awaited<ReturnType<typeof renderApp>>["user"], name: string) {
    await user.click(within(card(name)).getByRole("button", { name: "Stats" }));
    return within(screen.getByRole("group", { name: `${name} details` }));
  }

  const pidCell = (back: ReturnType<typeof within>) => back.getByText("pid").nextSibling;

  it("shows the pid of the process the Agent owns, and a dash when it has none", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const beta = makeAgent({ display_name: "beta", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha, beta] });
    core.processes = [makeProcess(alpha.agent_id, { pid: 4242 })];
    const { user } = await renderApp(core);

    const alphaBack = await openBack(user, "alpha");
    await waitFor(() => expect(pidCell(alphaBack)).toHaveTextContent("4242"));
    const betaBack = await openBack(user, "beta");
    expect(pidCell(betaBack)).toHaveTextContent("—");
  });

  it("follows the Core by event: the pid appears with the process and goes with it", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    const back = await openBack(user, "alpha");
    expect(pidCell(back)).toHaveTextContent("—");

    core.processes = [makeProcess(alpha.agent_id, { pid: 4242 })];
    await act(async () => core.emit("process.started", { agent_id: alpha.agent_id }));
    await waitFor(() => expect(pidCell(back)).toHaveTextContent("4242"));

    core.processes = [];
    await act(async () => core.emit("process.exited", { agent_id: alpha.agent_id }));
    await waitFor(() => expect(pidCell(back)).toHaveTextContent("—"));
  });
});

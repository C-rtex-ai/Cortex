import { act, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { BROWSER_CODE, FakeCore, deferred, errorDto, makeConnectedClient, makePending } from "./fakeCore";
import { openPage, renderApp } from "./renderApp";

async function openMcp(core: FakeCore, options: Parameters<typeof renderApp>[1] = {}) {
  const rendered = await renderApp(core, options);
  await openPage(rendered.user, "MCP");
  await screen.findByRole("heading", { name: "MCP" });
  return rendered;
}

/** The row of the request made by the client called `clientName` (use distinct names when several are pending). */
function request(clientName: string) {
  return screen.getByRole("group", { name: `Authorization request from ${clientName}` });
}

function clientsTable() {
  return within(screen.getByRole("table", { name: "Connected clients" }));
}

/** The text of the cells of each client row (the header row has column headers, not cells). */
function clientRows(): string[][] {
  return clientsTable()
    .getAllByRole("row")
    .map((row) => within(row).queryAllByRole("cell").map((cell) => cell.textContent ?? ""))
    .filter((cells) => cells.length > 0);
}

afterEach(() => {
  vi.useRealTimers();
});

describe("MCP screen", () => {
  it("opens from Extensions, replacing the other pages, with the sections of the ADR", async () => {
    const core = new FakeCore();
    await openMcp(core);

    expect(screen.getByRole("button", { name: "MCP" })).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("button", { name: "Extensions" })).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("button", { name: "Workspace" })).not.toHaveAttribute("aria-current");
    expect(screen.queryByRole("heading", { name: "Agents" })).toBeNull();
    expect(screen.queryByRole("textbox", { name: "Search agents" })).toBeNull();
    for (const section of ["Server", "Authorization requests", "Connected clients"]) {
      expect(screen.getByRole("heading", { name: section })).toBeInTheDocument();
    }
    expect(screen.getByRole("complementary", { name: "Agent console" })).toBeInTheDocument();
  });

  it("counts the requests and the clients in the header", async () => {
    const core = new FakeCore();
    core.pending = [makePending(), makePending()];
    core.mcpClients = [makeConnectedClient()];
    await openMcp(core);

    expect(await screen.findByText("2 pending · 1 client")).toBeInTheDocument();
  });

  describe("Server", () => {
    it("shows the local endpoint and the public URL", async () => {
      const core = new FakeCore();
      core.status = {
        ...core.status,
        mcp: { endpoint: "http://127.0.0.1:47821/mcp", public_url: "https://abc123-47821.brs.devtunnels.ms" },
      };
      await openMcp(core);

      expect(screen.getByText("Running")).toBeInTheDocument();
      expect(screen.getByText("http://127.0.0.1:47821/mcp")).toBeInTheDocument();
      expect(screen.getByText("https://abc123-47821.brs.devtunnels.ms")).toBeInTheDocument();
      expect(screen.queryByText("Local only")).toBeNull();
    });

    it("says it is local only without a public URL", async () => {
      const core = new FakeCore();
      core.status = { ...core.status, mcp: { endpoint: "http://127.0.0.1:47821/mcp", public_url: null } };
      await openMcp(core);

      expect(screen.getByText("http://127.0.0.1:47821/mcp")).toBeInTheDocument();
      expect(screen.getByText("Local only")).toBeInTheDocument();
    });

    it("says it is off, and has no addresses, when the Core reports no MCP server", async () => {
      const core = new FakeCore();
      const { user } = await openMcp(core);

      expect(screen.getByText("Off")).toBeInTheDocument();
      expect(screen.getByText(/The MCP server is off/)).toBeInTheDocument();
      // The setting to change is for someone who looks for it: it is behind Show details.
      expect(screen.queryByText(/mcp\.enabled/)).toBeNull();
      await user.click(screen.getByRole("button", { name: "Show details" }));
      expect(screen.getByText(/mcp\.enabled/)).toBeInTheDocument();
      expect(screen.queryByText("Local endpoint")).toBeNull();
      expect(screen.queryByText("Public URL")).toBeNull();
      expect(screen.queryByRole("heading", { name: "Local clients" })).toBeNull();
    });
  });

  // SEC-002: the user token is off until the user turns it on, and only Copy reads it.
  describe("Local clients", () => {
    function running(core: FakeCore) {
      core.status = { ...core.status, mcp: { endpoint: "http://127.0.0.1:47821/mcp", public_url: null } };
    }

    it("starts off, warns of full access, and turns on and off", async () => {
      const core = new FakeCore();
      running(core);
      const { user } = await openMcp(core);

      expect(await screen.findByText("User token off")).toBeInTheDocument();
      expect(screen.getByText(/acts as you, with full access to Cortex/)).toBeInTheDocument();
      await user.click(screen.getByRole("button", { name: "Turn on" }));
      expect(await screen.findByText("User token on")).toBeInTheDocument();
      expect(core.localToken.enabled).toBe(true);
      await user.click(screen.getByRole("button", { name: "Turn off" }));
      expect(await screen.findByText("User token off")).toBeInTheDocument();
      expect(core.callsTo("setLocalTokenEnabled")).toEqual([[true], [false]]);
    });

    it("offers neither Copy nor Regenerate while the token is off, and says why", async () => {
      const core = new FakeCore();
      running(core);
      const { user } = await openMcp(core);

      await screen.findByText("User token off");
      expect(screen.getByRole("button", { name: "Copy token" })).toBeDisabled();
      expect(screen.getByRole("button", { name: "Regenerate" })).toBeDisabled();
      expect(screen.getAllByText(/The server refuses the user token while it is off/).length).toBeGreaterThan(0);
      expect(core.callsTo("revealLocalToken")).toEqual([]);

      await user.click(screen.getByRole("button", { name: "Turn on" }));
      await screen.findByText("User token on");
      expect(screen.getByRole("button", { name: "Copy token" })).toBeEnabled();
      expect(screen.getByRole("button", { name: "Regenerate" })).toBeEnabled();
      expect(screen.queryByText(/The server refuses the user token while it is off/)).toBeNull();
    });

    it("copies the token only on Copy and regenerates it after a confirmation", async () => {
      const core = new FakeCore();
      core.localToken.enabled = true;
      running(core);
      const { user } = await openMcp(core);
      const writeText = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue();

      await screen.findByText("User token on");
      expect(core.callsTo("revealLocalToken")).toEqual([]);
      await user.click(screen.getByRole("button", { name: "Copy token" }));
      await waitFor(() => expect(writeText).toHaveBeenCalledWith("a".repeat(64)));
      expect(screen.getByRole("button", { name: "Copied" })).toBeInTheDocument();

      await user.click(screen.getByRole("button", { name: "Regenerate" }));
      expect(core.callsTo("regenerateLocalToken")).toEqual([]);
      expect(screen.getByText("Clients with the old token stop working.")).toBeInTheDocument();
      await user.click(screen.getByRole("button", { name: "Confirm regenerate" }));
      await waitFor(() => expect(core.callsTo("regenerateLocalToken")).toEqual([[]]));
      expect(core.localToken.value).not.toBe("a".repeat(64));
    });
  });

  describe("Authorization requests", () => {
    it("lists a request with the client, the return host, how long ago it was made and the time left", async () => {
      const core = new FakeCore();
      const pending = makePending({
        client_name: "ChatGPT",
        redirect_host: "chatgpt.com",
        requested_at: new Date(Date.now() - 12_000).toISOString(),
        expires_at: new Date(Date.now() + 4 * 60_000 + 30_000).toISOString(),
      });
      core.pending = [pending];
      await openMcp(core);

      const row = within(await screen.findByRole("group", { name: "Authorization request from ChatGPT" }));
      expect(row.getByText("ChatGPT")).toBeInTheDocument();
      expect(row.getByText("chatgpt.com")).toBeInTheDocument();
      expect(row.getByText(/^requested 1[2-4] s ago$/)).toBeInTheDocument();
      expect(row.getByText(/^4:\d{2} left$/)).toBeInTheDocument();
      expect(row.getByRole("button", { name: "Approve" })).toBeEnabled();
      expect(row.getByRole("button", { name: "Deny" })).toBeEnabled();
      expect(screen.getByText("1 pending")).toBeInTheDocument();
      expect(screen.queryByText("No authorization requests.", { exact: false })).toBeNull();
    });

    it("counts minutes once a request is a minute old", async () => {
      const core = new FakeCore();
      core.pending = [makePending({ client_name: "ChatGPT", requested_at: new Date(Date.now() - 125_000).toISOString() })];
      await openMcp(core);

      const row = within(await screen.findByRole("group", { name: "Authorization request from ChatGPT" }));
      expect(row.getByText("requested 2 min ago")).toBeInTheDocument();
    });

    it("never shows a code to approve with: the user has to read it in the browser", async () => {
      const core = new FakeCore();
      core.pending = [makePending({ client_name: "ChatGPT" })];
      core.browserCodes.set(core.pending[0]!.request_id, "K7MP-4XQ2");
      const { user } = await openMcp(core);
      await user.click(within(await screen.findByRole("group", { name: "Authorization request from ChatGPT" })).getByRole("button", { name: "Approve" }));
      await screen.findByRole("textbox", { name: "Code shown in your browser" });

      // Neither the code of the browser page nor anything shaped like one is on screen.
      expect(document.body.textContent).not.toContain("K7MP-4XQ2");
      expect(document.body.textContent).not.toMatch(/\b[A-Z0-9]{4}-[A-Z0-9]{4}\b/);
      expect(screen.getByRole("textbox", { name: "Code shown in your browser" })).toHaveValue("");
    });

    it("lists every request, oldest first, each with its own buttons", async () => {
      const core = new FakeCore();
      core.pending = [makePending({ client_name: "First client" }), makePending({ client_name: "Second client" })];
      await openMcp(core);

      await screen.findByRole("group", { name: "Authorization request from First client" });
      const groups = screen.getAllByRole("group", { name: /^Authorization request / });
      expect(groups.map((group) => group.getAttribute("aria-label"))).toEqual([
        "Authorization request from First client",
        "Authorization request from Second client",
      ]);
      expect(within(request("First client")).getByRole("button", { name: "Approve" })).toBeEnabled();
      expect(within(request("Second client")).getByRole("button", { name: "Deny" })).toBeEnabled();
    });

    it("never shows the id of the request, which is a secret", async () => {
      const core = new FakeCore();
      const pending = makePending({ request_id: "request-id-that-must-stay-hidden" });
      core.pending = [pending];
      const { user } = await openMcp(core);
      await user.click(within(await screen.findByRole("group", { name: /^Authorization request / })).getByRole("button", { name: "Approve" }));
      await screen.findByRole("textbox", { name: "Code shown in your browser" });

      expect(document.body.innerHTML).not.toContain(pending.request_id);
    });

    it("shows an empty state, with the explanation, when nothing is pending", async () => {
      const core = new FakeCore();
      await openMcp(core);

      expect(await screen.findByText(/^No authorization requests\./)).toBeInTheDocument();
      expect(screen.getByText("0 pending")).toBeInTheDocument();
      expect(screen.queryByText(/More than one request/)).toBeNull();
    });

    it("warns, above the list, that only the request whose code the browser shows is to be approved when two are waiting", async () => {
      const core = new FakeCore();
      core.pending = [makePending({ client_name: "ChatGPT" }), makePending({ client_name: "ChatGPT" })];
      await openMcp(core);

      const warning = await screen.findByText(
        "More than one request is waiting. Approve only the one whose code your browser shows; deny the others.",
      );
      const requests = screen.getAllByRole("group", { name: "Authorization request from ChatGPT" });
      expect(requests).toHaveLength(2);
      // Above the list: before the first request in the document.
      expect(warning.compareDocumentPosition(requests[0]!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    });

    it("has no warning with a single request, and drops it once the others are decided", async () => {
      const core = new FakeCore();
      core.pending = [makePending({ client_name: "First client" }), makePending({ client_name: "Second client" })];
      const { user } = await openMcp(core);
      await screen.findByText(/^More than one request is waiting\./);

      await user.click(within(request("Second client")).getByRole("button", { name: "Deny" }));

      await waitFor(() => expect(screen.queryByText(/^More than one request is waiting\./)).toBeNull());
      expect(request("First client")).toBeInTheDocument();
    });

    it("opens a form for the code inside the row when Approve is pressed, and decides nothing yet", async () => {
      const core = new FakeCore();
      core.pending = [makePending({ client_name: "ChatGPT" }), makePending({ client_name: "Other client" })];
      const { user } = await openMcp(core);

      await user.click(within(await screen.findByRole("group", { name: "Authorization request from ChatGPT" })).getByRole("button", { name: "Approve" }));

      const row = within(request("ChatGPT"));
      const input = row.getByRole("textbox", { name: "Code shown in your browser" });
      expect(input).toHaveAttribute("placeholder", "XXXX-XXXX");
      expect(input).toHaveAttribute("maxlength", "9");
      expect(input).toHaveFocus();
      expect(row.getByRole("button", { name: "Confirm" })).toBeDisabled();
      expect(row.getByRole("button", { name: "Cancel" })).toBeEnabled();
      expect(row.queryByRole("button", { name: "Approve" })).toBeNull();
      // Only that row asks for a code.
      expect(within(request("Other client")).queryByRole("textbox")).toBeNull();
      expect(core.callsTo("decideAuthorization")).toEqual([]);
    });

    it("closes the form with Cancel or Escape, deciding nothing and forgetting the code", async () => {
      const core = new FakeCore();
      core.pending = [makePending({ client_name: "ChatGPT" })];
      const { user } = await openMcp(core);
      const open = async () => {
        await user.click(within(await screen.findByRole("group", { name: "Authorization request from ChatGPT" })).getByRole("button", { name: "Approve" }));
        return within(request("ChatGPT")).getByRole("textbox", { name: "Code shown in your browser" });
      };

      await user.type(await open(), "K7MP");
      await user.click(within(request("ChatGPT")).getByRole("button", { name: "Cancel" }));
      expect(within(request("ChatGPT")).queryByRole("textbox")).toBeNull();
      expect(within(request("ChatGPT")).getByRole("button", { name: "Approve" })).toBeEnabled();

      const again = await open();
      expect(again).toHaveValue("");
      await user.keyboard("{Escape}");
      expect(within(request("ChatGPT")).queryByRole("textbox")).toBeNull();
      expect(core.callsTo("decideAuthorization")).toEqual([]);
    });

    it("approves with the code typed, then connects the client and empties the list", async () => {
      const core = new FakeCore();
      const pending = makePending({ client_name: "ChatGPT" });
      core.pending = [pending];
      core.browserCodes.set(pending.request_id, "K7MP-4XQ2");
      const { user } = await openMcp(core);
      await user.click(within(await screen.findByRole("group", { name: "Authorization request from ChatGPT" })).getByRole("button", { name: "Approve" }));

      await user.type(within(request("ChatGPT")).getByRole("textbox", { name: "Code shown in your browser" }), "K7MP-4XQ2");
      expect(within(request("ChatGPT")).getByRole("button", { name: "Confirm" })).toBeEnabled();
      await user.click(within(request("ChatGPT")).getByRole("button", { name: "Confirm" }));

      expect(core.callsTo("decideAuthorization")).toEqual([[pending.request_id, true, "K7MP-4XQ2"]]);
      await waitFor(() => expect(screen.queryByRole("group", { name: /^Authorization request / })).toBeNull());
      expect(screen.getByText(/^No authorization requests\./)).toBeInTheDocument();
      await waitFor(() => expect(clientRows()).toHaveLength(1));
      expect(clientRows()[0]?.[0]).toBe("ChatGPT");
      expect(screen.queryByRole("alert")).toBeNull();
    });

    it("confirms with Enter too, sending the code as typed", async () => {
      const core = new FakeCore();
      const pending = makePending({ client_name: "ChatGPT" });
      core.pending = [pending];
      const { user } = await openMcp(core);
      await user.click(within(await screen.findByRole("group", { name: "Authorization request from ChatGPT" })).getByRole("button", { name: "Approve" }));

      // The Core ignores case, spaces and hyphens: the window does not reshape what was typed.
      await user.type(within(request("ChatGPT")).getByRole("textbox", { name: "Code shown in your browser" }), "k7mp 4xq2{Enter}");

      expect(core.callsTo("decideAuthorization")).toEqual([[pending.request_id, true, "k7mp 4xq2"]]);
      await waitFor(() => expect(clientRows()).toHaveLength(1));
    });

    it("says the code does not match, under the input, and keeps the form open and the request pending", async () => {
      const core = new FakeCore();
      const pending = makePending({ client_name: "ChatGPT" });
      core.pending = [pending];
      core.browserCodes.set(pending.request_id, "K7MP-4XQ2");
      const { user } = await openMcp(core);
      await user.click(within(await screen.findByRole("group", { name: "Authorization request from ChatGPT" })).getByRole("button", { name: "Approve" }));
      const input = within(request("ChatGPT")).getByRole("textbox", { name: "Code shown in your browser" });

      await user.type(input, "ZZZZ-9999");
      await user.click(within(request("ChatGPT")).getByRole("button", { name: "Confirm" }));

      const message =
        "The code does not match this request. Use the code shown on the browser page where you started the connection.";
      const alert = await within(request("ChatGPT")).findByRole("alert");
      expect(alert).toHaveTextContent(message);
      // Under the input, not in the section's notice.
      expect(screen.getAllByRole("alert")).toEqual([alert]);
      expect(input).toHaveAttribute("aria-invalid", "true");
      expect(input).toHaveAccessibleDescription(message);
      expect(input).toHaveFocus();
      // Still waiting, still asking, nobody connected.
      expect(core.callsTo("decideAuthorization")).toEqual([[pending.request_id, true, "ZZZZ-9999"]]);
      expect(within(request("ChatGPT")).getByRole("button", { name: "Confirm" })).toBeEnabled();
      expect(within(request("ChatGPT")).getByRole("button", { name: "Deny" })).toBeEnabled();
      expect(screen.getByText("1 pending")).toBeInTheDocument();
      expect(screen.queryByRole("table", { name: "Connected clients" })).toBeNull();

      // Typing again clears the message, and the right code goes through.
      await user.clear(input);
      expect(screen.queryByRole("alert")).toBeNull();
      expect(input).toHaveAttribute("aria-invalid", "false");
      await user.type(input, "K7MP-4XQ2");
      await user.click(within(request("ChatGPT")).getByRole("button", { name: "Confirm" }));
      await waitFor(() => expect(clientRows()).toHaveLength(1));
      expect(screen.queryByRole("group", { name: /^Authorization request / })).toBeNull();
      expect(screen.queryByRole("alert")).toBeNull();
    });

    it("shows the mismatch again when the same wrong code is confirmed twice", async () => {
      const core = new FakeCore();
      core.pending = [makePending({ client_name: "ChatGPT" })];
      const { user } = await openMcp(core);
      await user.click(within(await screen.findByRole("group", { name: "Authorization request from ChatGPT" })).getByRole("button", { name: "Approve" }));
      await user.type(within(request("ChatGPT")).getByRole("textbox", { name: "Code shown in your browser" }), "ZZZZ-9999");

      await user.click(within(request("ChatGPT")).getByRole("button", { name: "Confirm" }));
      await within(request("ChatGPT")).findByRole("alert");
      await user.click(within(request("ChatGPT")).getByRole("button", { name: "Confirm" }));

      await waitFor(() => expect(core.callsTo("decideAuthorization")).toHaveLength(2));
      expect(await within(request("ChatGPT")).findByRole("alert")).toBeInTheDocument();
      expect(screen.getAllByRole("alert")).toHaveLength(1);
    });

    it("denies a request with its id in a single click and connects nobody", async () => {
      const core = new FakeCore();
      const pending = makePending({ client_name: "ChatGPT" });
      core.pending = [pending];
      const { user } = await openMcp(core);

      await user.click(within(await screen.findByRole("group", { name: "Authorization request from ChatGPT" })).getByRole("button", { name: "Deny" }));

      expect(core.callsTo("decideAuthorization")).toEqual([[pending.request_id, false, undefined]]);
      await waitFor(() => expect(screen.queryByRole("group", { name: /^Authorization request / })).toBeNull());
      expect(await screen.findByText(/^No connected clients\./)).toBeInTheDocument();
    });

    it("still denies with one click while the form for the code is open", async () => {
      const core = new FakeCore();
      const pending = makePending({ client_name: "ChatGPT" });
      core.pending = [pending];
      const { user } = await openMcp(core);
      await user.click(within(await screen.findByRole("group", { name: "Authorization request from ChatGPT" })).getByRole("button", { name: "Approve" }));
      await user.type(within(request("ChatGPT")).getByRole("textbox", { name: "Code shown in your browser" }), "K7MP");

      await user.click(within(request("ChatGPT")).getByRole("button", { name: "Deny" }));

      expect(core.callsTo("decideAuthorization")).toEqual([[pending.request_id, false, undefined]]);
      await waitFor(() => expect(screen.queryByRole("group", { name: /^Authorization request / })).toBeNull());
    });

    it("decides only the request whose button was pressed", async () => {
      const core = new FakeCore();
      const first = makePending({ client_name: "First client" });
      const second = makePending({ client_name: "Second client" });
      core.pending = [first, second];
      const { user } = await openMcp(core);

      await user.click(within(await screen.findByRole("group", { name: "Authorization request from Second client" })).getByRole("button", { name: "Deny" }));

      expect(core.callsTo("decideAuthorization")).toEqual([[second.request_id, false, undefined]]);
      await waitFor(() => expect(screen.queryByRole("group", { name: "Authorization request from Second client" })).toBeNull());
      expect(request("First client")).toBeInTheDocument();
    });

    it("shows the action in progress and blocks the row until the Core answers", async () => {
      const core = new FakeCore();
      core.pending = [makePending({ client_name: "ChatGPT" }), makePending({ client_name: "Other client" })];
      const answer = deferred<void>();
      core.decideAuthorization = async (requestId, approve, userCode) => {
        core.calls.push({ method: "decideAuthorization", args: [requestId, approve, userCode] });
        await answer.promise;
        core.pending = core.pending.filter((candidate) => candidate.request_id !== requestId);
      };
      const { user } = await openMcp(core);
      await user.click(within(await screen.findByRole("group", { name: "Authorization request from ChatGPT" })).getByRole("button", { name: "Approve" }));
      await user.type(within(request("ChatGPT")).getByRole("textbox", { name: "Code shown in your browser" }), "K7MP-4XQ2");

      await user.click(within(request("ChatGPT")).getByRole("button", { name: "Confirm" }));

      const row = within(request("ChatGPT"));
      expect(row.getByRole("button", { name: "Approving…" })).toBeDisabled();
      expect(row.getByRole("button", { name: "Cancel" })).toBeDisabled();
      expect(row.getByRole("button", { name: "Deny" })).toBeDisabled();
      // Another request is not held back.
      expect(within(request("Other client")).getByRole("button", { name: "Approve" })).toBeEnabled();
      expect(core.callsTo("decideAuthorization")).toHaveLength(1);

      await act(async () => answer.resolve());
      await waitFor(() => expect(screen.queryByRole("group", { name: "Authorization request from ChatGPT" })).toBeNull());
    });

    it("shows a request that is gone as an error and takes it off the list", async () => {
      const core = new FakeCore();
      core.pending = [makePending({ client_name: "ChatGPT" })];
      // The request expired in the Core after the window listed it.
      core.decideAuthorization = async (requestId, approve, userCode) => {
        core.calls.push({ method: "decideAuthorization", args: [requestId, approve, userCode] });
        core.pending = [];
        throw errorDto("oauth.request_not_found", "The authorization request expired, was decided already or does not exist", {
          remediation: "Ask the client to start the authorization again.",
        });
      };
      const { user } = await openMcp(core);
      await user.click(within(await screen.findByRole("group", { name: "Authorization request from ChatGPT" })).getByRole("button", { name: "Approve" }));
      await user.type(within(request("ChatGPT")).getByRole("textbox", { name: "Code shown in your browser" }), "K7MP-4XQ2");

      await user.click(within(request("ChatGPT")).getByRole("button", { name: "Confirm" }));

      const alert = await screen.findByRole("alert");
      expect(alert).toHaveTextContent("The authorization request expired, was decided already or does not exist");
      expect(alert).toHaveTextContent("Ask the client to start the authorization again.");
      expect(alert).not.toHaveTextContent("oauth.request_not_found");
      await user.click(within(alert).getByRole("button", { name: "Show details" }));
      expect(alert).toHaveTextContent("oauth.request_not_found");
      await waitFor(() => expect(screen.queryByRole("group", { name: /^Authorization request / })).toBeNull());

      await user.click(within(alert).getByRole("button", { name: "Dismiss" }));
      expect(screen.queryByRole("alert")).toBeNull();
    });

    it("keeps the request and the form, with the buttons enabled again, when the decision fails for another reason", async () => {
      const core = new FakeCore();
      core.pending = [makePending({ client_name: "ChatGPT" })];
      core.decideAuthorization = async () => {
        throw errorDto("storage.write_failed", "The client could not be saved", { category: "integration" });
      };
      const { user } = await openMcp(core);
      await user.click(within(await screen.findByRole("group", { name: "Authorization request from ChatGPT" })).getByRole("button", { name: "Approve" }));
      await user.type(within(request("ChatGPT")).getByRole("textbox", { name: "Code shown in your browser" }), "K7MP-4XQ2");

      await user.click(within(request("ChatGPT")).getByRole("button", { name: "Confirm" }));

      const alert = await screen.findByRole("alert");
      expect(alert).toHaveTextContent("The client could not be saved");
      // The section's notice, not the "code does not match" message of the input.
      expect(screen.queryByText(/does not match this request/)).toBeNull();
      expect(within(request("ChatGPT")).getByRole("textbox", { name: "Code shown in your browser" })).toHaveValue("K7MP-4XQ2");
      expect(within(request("ChatGPT")).getByRole("button", { name: "Confirm" })).toBeEnabled();
      expect(within(request("ChatGPT")).getByRole("button", { name: "Deny" })).toBeEnabled();
    });

    it("counts the time down and blocks a request that ran out, which is read again", async () => {
      vi.useFakeTimers({ toFake: ["Date", "setInterval", "clearInterval"] });
      const core = new FakeCore();
      core.pending = [makePending({ client_name: "ChatGPT", expires_at: new Date(Date.now() + 3_000).toISOString() })];
      await openMcp(core);
      const row = within(await screen.findByRole("group", { name: "Authorization request from ChatGPT" }));
      expect(row.getByText("0:03 left")).toBeInTheDocument();
      expect(row.getByText("requested 0 s ago")).toBeInTheDocument();
      const readsBefore = core.callsTo("listPendingAuthorizations").length;

      await act(async () => {
        vi.advanceTimersByTime(1_000);
      });
      expect(row.getByText("0:02 left")).toBeInTheDocument();
      expect(row.getByText("requested 1 s ago")).toBeInTheDocument();

      // The Core drops it at the deadline; the window reads again once it passes.
      core.pending = [];
      await act(async () => {
        vi.advanceTimersByTime(2_000);
      });
      await waitFor(() => expect(core.callsTo("listPendingAuthorizations").length).toBeGreaterThan(readsBefore));
      await waitFor(() => expect(screen.queryByRole("group", { name: /^Authorization request / })).toBeNull());
    });

    it("disables the buttons of a request that shows as expired", async () => {
      const core = new FakeCore();
      // The Core still lists it (a clock apart), but its time is up.
      core.pending = [makePending({ client_name: "ChatGPT", expires_at: new Date(Date.now() - 1_000).toISOString() })];
      await openMcp(core);

      const row = within(await screen.findByRole("group", { name: "Authorization request from ChatGPT" }));
      expect(row.getByText("Expired")).toBeInTheDocument();
      expect(row.getByRole("button", { name: "Approve" })).toBeDisabled();
      expect(row.getByRole("button", { name: "Deny" })).toBeDisabled();
    });
  });

  describe("Connected clients", () => {
    it("lists the clients with their return hosts and the date they were authorized", async () => {
      const core = new FakeCore();
      const client = makeConnectedClient({
        client_name: "ChatGPT",
        redirect_hosts: ["chatgpt.com", "localhost:8080"],
        authorized_at: "2026-10-10T14:46:21.000Z",
      });
      core.mcpClients = [client];
      await openMcp(core);

      await waitFor(() => expect(clientRows()).toHaveLength(1));
      expect(
        clientsTable()
          .getAllByRole("columnheader")
          .map((header) => header.textContent),
      ).toEqual(["Client", "Returns to", "Authorized", ""]);
      const [name, hosts, authorized] = clientRows()[0] ?? [];
      expect([name, hosts]).toEqual(["ChatGPT", "chatgpt.com, localhost:8080"]);
      expect(authorized).toMatch(/^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}$/);
      expect(clientsTable().getByTitle(client.authorized_at)).toHaveTextContent(authorized ?? "");
      expect(screen.getByText("1 connected")).toBeInTheDocument();
      expect(screen.queryByText(/^No connected clients\./)).toBeNull();
    });

    it("shows an empty state, with the explanation, when no client is connected", async () => {
      const core = new FakeCore();
      await openMcp(core);

      expect(await screen.findByText(/^No connected clients\./)).toBeInTheDocument();
      expect(screen.getByText("0 connected")).toBeInTheDocument();
      expect(screen.queryByRole("table", { name: "Connected clients" })).toBeNull();
    });

    it("asks for confirmation before it revokes, and Cancel leaves the client alone", async () => {
      const core = new FakeCore();
      core.mcpClients = [makeConnectedClient({ client_name: "ChatGPT" })];
      const { user } = await openMcp(core);
      await waitFor(() => expect(clientRows()).toHaveLength(1));

      await user.click(clientsTable().getByRole("button", { name: "Revoke" }));

      expect(core.callsTo("revokeMcpClient")).toEqual([]);
      expect(clientsTable().getByText("Revoke access?")).toBeInTheDocument();
      expect(clientsTable().queryByRole("button", { name: "Revoke" })).toBeNull();

      await user.click(clientsTable().getByRole("button", { name: "Cancel" }));
      expect(core.callsTo("revokeMcpClient")).toEqual([]);
      expect(clientsTable().getByRole("button", { name: "Revoke" })).toBeInTheDocument();
      expect(clientsTable().queryByText("Revoke access?")).toBeNull();
    });

    it("revokes the client once confirmed, then shows the empty state", async () => {
      const core = new FakeCore();
      const client = makeConnectedClient({ client_name: "ChatGPT" });
      const other = makeConnectedClient({ client_name: "Other client" });
      core.mcpClients = [client, other];
      const { user } = await openMcp(core);
      await waitFor(() => expect(clientRows()).toHaveLength(2));

      const row = within(screen.getAllByRole("row").find((candidate) => candidate.textContent?.includes("ChatGPT"))!);
      await user.click(row.getByRole("button", { name: "Revoke" }));
      await user.click(row.getByRole("button", { name: "Confirm revoke" }));

      expect(core.callsTo("revokeMcpClient")).toEqual([[client.client_id]]);
      await waitFor(() => expect(clientRows().map((cells) => cells[0])).toEqual(["Other client"]));
      expect(screen.getByText("1 connected")).toBeInTheDocument();
      expect(screen.queryByRole("alert")).toBeNull();
    });

    it("shows the revocation in progress and blocks its buttons until the Core answers", async () => {
      const core = new FakeCore();
      core.mcpClients = [makeConnectedClient({ client_name: "ChatGPT" })];
      const answer = deferred<void>();
      core.revokeMcpClient = async (clientId) => {
        core.calls.push({ method: "revokeMcpClient", args: [clientId] });
        await answer.promise;
        core.mcpClients = [];
      };
      const { user } = await openMcp(core);
      await waitFor(() => expect(clientRows()).toHaveLength(1));

      await user.click(clientsTable().getByRole("button", { name: "Revoke" }));
      await user.click(clientsTable().getByRole("button", { name: "Confirm revoke" }));

      expect(clientsTable().getByRole("button", { name: "Revoking…" })).toBeDisabled();
      expect(clientsTable().getByRole("button", { name: "Cancel" })).toBeDisabled();

      await act(async () => answer.resolve());
      expect(await screen.findByText(/^No connected clients\./)).toBeInTheDocument();
    });

    it("shows why a revocation failed and keeps the client listed", async () => {
      const core = new FakeCore();
      core.mcpClients = [makeConnectedClient({ client_name: "ChatGPT" })];
      core.revokeMcpClient = async () => {
        throw errorDto("storage.write_failed", "The revocation could not be saved", {
          category: "integration",
          remediation: "Free some disk space.",
        });
      };
      const { user } = await openMcp(core);
      await waitFor(() => expect(clientRows()).toHaveLength(1));

      await user.click(clientsTable().getByRole("button", { name: "Revoke" }));
      await user.click(clientsTable().getByRole("button", { name: "Confirm revoke" }));

      const alert = await screen.findByRole("alert");
      expect(alert).toHaveTextContent("The revocation could not be saved");
      expect(alert).toHaveTextContent("Free some disk space.");
      expect(clientRows()).toHaveLength(1);
      // Back to the first step: a new revocation asks again.
      expect(clientsTable().getByRole("button", { name: "Revoke" })).toBeInTheDocument();
      expect(clientsTable().queryByText("Revoke access?")).toBeNull();
    });
  });

  describe("freshness", () => {
    it("reads both lists when the screen opens", async () => {
      const core = new FakeCore();
      await openMcp(core);

      await waitFor(() => {
        expect(core.callsTo("listPendingAuthorizations").length).toBeGreaterThanOrEqual(2);
        expect(core.callsTo("listMcpClients").length).toBeGreaterThanOrEqual(2);
      });
    });

    it("shows a request the moment the Core announces it", async () => {
      const core = new FakeCore();
      await openMcp(core);
      await screen.findByText(/^No authorization requests\./);

      await act(async () => {
        core.announceAuthorization(makePending({ client_name: "Late client" }));
      });

      expect(await screen.findByRole("group", { name: "Authorization request from Late client" })).toBeInTheDocument();
      expect(screen.queryByText(/^No authorization requests\./)).toBeNull();
    });

    it("drops a request another surface decided, and lists the client it connected", async () => {
      const core = new FakeCore();
      const pending = makePending({ client_name: "ChatGPT" });
      core.pending = [pending];
      await openMcp(core);
      await screen.findByRole("group", { name: "Authorization request from ChatGPT" });

      await act(async () => core.decideAuthorization(pending.request_id, true, BROWSER_CODE));

      await waitFor(() => expect(screen.queryByRole("group", { name: /^Authorization request / })).toBeNull());
      await waitFor(() => expect(clientRows()).toHaveLength(1));
    });

    it("drops a client revoked elsewhere", async () => {
      const core = new FakeCore();
      const client = makeConnectedClient();
      core.mcpClients = [client];
      await openMcp(core);
      await waitFor(() => expect(clientRows()).toHaveLength(1));

      await act(async () => core.revokeMcpClient(client.client_id));

      expect(await screen.findByText(/^No connected clients\./)).toBeInTheDocument();
    });

    it("refreshes from the header button", async () => {
      const core = new FakeCore();
      const { user } = await openMcp(core);
      await screen.findByText(/^No authorization requests\./);
      core.pending = [makePending({ client_name: "Refreshed client" })];

      await user.click(screen.getByRole("button", { name: "Refresh" }));

      expect(await screen.findByRole("group", { name: "Authorization request from Refreshed client" })).toBeInTheDocument();
    });

    it("shows why the lists could not be read, and keeps what it had", async () => {
      const core = new FakeCore();
      const client = makeConnectedClient({ client_name: "ChatGPT" });
      core.mcpClients = [client];
      const { user } = await openMcp(core);
      await waitFor(() => expect(clientRows()).toHaveLength(1));

      core.listPendingAuthorizations = async () => {
        throw errorDto("core.unavailable", "The Core is not answering", { category: "internal" });
      };
      await user.click(screen.getByRole("button", { name: "Refresh" }));

      expect(await screen.findByRole("alert")).toHaveTextContent("The Core is not answering");
      expect(clientRows()).toHaveLength(1);
    });

    it("stops listening when the app goes away", async () => {
      const core = new FakeCore();
      const { unmount } = await openMcp(core);
      await waitFor(() => expect(core.listenerCount).toBeGreaterThan(0));

      unmount();

      expect(core.listenerCount).toBe(0);
    });
  });

  // The count rides on the Extensions area, so a request waiting for approval is seen from any page (ADR 0044).
  describe("sidebar badge", () => {
    const named = (count: number) => `${count} pending authorization ${count === 1 ? "request" : "requests"}`;
    const badge = (count: number) => screen.queryByRole("button", { name: `Extensions ${named(count)}` });

    it("counts the pending requests from any screen, without opening MCP", async () => {
      const core = new FakeCore();
      core.pending = [makePending(), makePending()];
      await renderApp(core);

      expect(await screen.findByRole("button", { name: "Extensions 2 pending authorization requests" })).toBeInTheDocument();
      expect(screen.getByRole("heading", { name: "Agents" })).toBeInTheDocument();
    });

    it("has no badge when nothing is pending", async () => {
      const core = new FakeCore();
      await renderApp(core);
      await waitFor(() => expect(core.callsTo("listPendingAuthorizations")).toHaveLength(1));

      expect(screen.queryByRole("button", { name: /pending authorization/ })).toBeNull();
      expect(screen.getByRole("button", { name: "Extensions" })).toBeInTheDocument();
    });

    it("follows the events: up on a request, down on a decision", async () => {
      const core = new FakeCore();
      await renderApp(core);
      await waitFor(() => expect(core.callsTo("listPendingAuthorizations")).toHaveLength(1));
      expect(badge(1)).toBeNull();

      let first!: ReturnType<typeof makePending>;
      await act(async () => {
        first = core.announceAuthorization(makePending());
      });
      expect(await screen.findByRole("button", { name: "Extensions 1 pending authorization request" })).toBeInTheDocument();

      await act(async () => {
        core.announceAuthorization(makePending());
      });
      expect(await screen.findByRole("button", { name: "Extensions 2 pending authorization requests" })).toBeInTheDocument();

      await act(async () => core.decideAuthorization(first.request_id, false));
      expect(await screen.findByRole("button", { name: "Extensions 1 pending authorization request" })).toBeInTheDocument();
      expect(badge(2)).toBeNull();
    });

    it("goes away when the last request is decided in the MCP screen", async () => {
      const core = new FakeCore();
      core.pending = [makePending({ client_name: "ChatGPT" })];
      const { user } = await openMcp(core);
      // On the area and on the MCP page item.
      expect(await screen.findAllByRole("img", { name: "1 pending authorization request" })).toHaveLength(2);

      await user.click(within(await screen.findByRole("group", { name: "Authorization request from ChatGPT" })).getByRole("button", { name: "Deny" }));

      await waitFor(() => expect(screen.queryByRole("img", { name: /pending authorization/ })).toBeNull());
      expect(screen.queryByRole("button", { name: /^Extensions .*pending authorization/ })).toBeNull();
      expect(screen.getByRole("button", { name: "MCP" })).toHaveAttribute("aria-current", "page");
    });

    it("stays visible on the Processes screen", async () => {
      const core = new FakeCore();
      core.pending = [makePending()];
      const { user } = await renderApp(core);
      await openPage(user, "Processes");
      await screen.findByRole("heading", { name: "Processes" });

      expect(await screen.findByRole("button", { name: "Extensions 1 pending authorization request" })).toBeInTheDocument();
    });

    it("is on the MCP item of the Extensions pages too, once the area is open", async () => {
      const core = new FakeCore();
      core.pending = [makePending()];
      await openMcp(core);

      const nav = within(screen.getByRole("navigation", { name: "Extensions pages" }));
      expect(await nav.findByRole("img", { name: "1 pending authorization request" })).toBeInTheDocument();
    });
  });
});

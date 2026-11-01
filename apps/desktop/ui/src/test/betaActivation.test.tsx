import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { App } from "../App";
import { BetaActivation } from "../beta/BetaActivation";
import * as beta from "../feedback/betaFeedback";
import { FakeCore } from "./fakeCore";

vi.mock("../feedback/betaFeedback", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../feedback/betaFeedback")>()),
  checkActivationCode: vi.fn(),
}));

const CODE = "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789_-abcde";
const check = vi.mocked(beta.checkActivationCode);

function withoutCode() {
  const core = new FakeCore();
  core.betaToken = null;
  return core;
}

function gateWith(core: FakeCore) {
  const onActivated = vi.fn();
  render(<BetaActivation client={core} onActivated={onActivated} />);
  return { onActivated, user: userEvent.setup() };
}

const field = () => screen.getByLabelText("Activation code") as HTMLInputElement;
const activate = () => screen.getByRole("button", { name: "Activate" });

describe("BetaActivation", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    check.mockResolvedValue({ kind: "ok" });
  });

  it("refuses a code of the wrong shape before asking the beta service", async () => {
    const core = withoutCode();
    const { user, onActivated } = gateWith(core);

    await user.type(field(), "too short");
    await user.click(activate());

    expect(await screen.findByRole("alert")).toHaveTextContent("The activation code has 43 characters");
    expect(check).not.toHaveBeenCalled();
    expect(onActivated).not.toHaveBeenCalled();
    expect(core.betaToken).toBeNull();
  });

  it("checks the code, keeps it on this computer, then opens the app", async () => {
    const core = withoutCode();
    const { user, onActivated } = gateWith(core);

    await user.type(field(), `  ${CODE}  `);
    await user.click(activate());

    await waitFor(() => expect(onActivated).toHaveBeenCalledTimes(1));
    expect(check).toHaveBeenCalledWith(CODE);
    expect(core.betaToken).toBe(CODE);
  });

  it("says a code that is not valid, keeps it in the field, and keeps nothing", async () => {
    check.mockResolvedValue({ kind: "invalid" });
    const core = withoutCode();
    const { user, onActivated } = gateWith(core);
    await user.type(field(), CODE);

    await user.click(activate());

    expect(await screen.findByRole("alert")).toHaveTextContent("This code is not valid or has expired.");
    expect(field().value).toBe(CODE);
    expect(core.betaToken).toBeNull();
    expect(onActivated).not.toHaveBeenCalled();
  });

  it("says how long to wait after too many attempts", async () => {
    check.mockResolvedValue({ kind: "rate_limited", retryAfterSeconds: 600 });
    const { user } = gateWith(withoutCode());
    await user.type(field(), CODE);

    await user.click(activate());

    expect(await screen.findByRole("alert")).toHaveTextContent("Try again in about 10 minutes.");
  });

  it("lets the person try again after the service could not be reached, without retyping", async () => {
    check.mockResolvedValueOnce({ kind: "unreachable" }).mockResolvedValueOnce({ kind: "ok" });
    const core = withoutCode();
    const { user, onActivated } = gateWith(core);
    await user.type(field(), CODE);

    await user.click(activate());
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not reach the beta service");
    expect(field().value).toBe(CODE);

    await user.click(activate());
    await waitFor(() => expect(onActivated).toHaveBeenCalledTimes(1));
    expect(core.betaToken).toBe(CODE);
  });

  it("says when the code cannot be kept on this computer, and does not open the app", async () => {
    const core = withoutCode();
    core.storeFails = true;
    const { user, onActivated } = gateWith(core);
    await user.type(field(), CODE);

    await user.click(activate());

    expect(await screen.findByRole("alert")).toHaveTextContent("Cortex could not keep the code on this computer.");
    expect(onActivated).not.toHaveBeenCalled();
    expect(core.betaToken).toBeNull();
  });
});

describe("the start of the app", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    check.mockResolvedValue({ kind: "ok" });
  });

  it("asks for the code before any part of the app opens, when the install has none", async () => {
    render(<App client={withoutCode()} />);

    expect(await screen.findByRole("heading", { name: "Activate Cortex" })).toBeInTheDocument();
    expect(screen.queryByRole("navigation", { name: "Primary" })).toBeNull();
  });

  it("opens the app straight away when the code is kept, and does not ask again", async () => {
    render(<App client={new FakeCore()} />);

    expect(await screen.findByRole("navigation", { name: "Primary" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Activate Cortex" })).toBeNull();
  });

  it("opens the app after the code is entered on the first start", async () => {
    const core = withoutCode();
    const user = userEvent.setup();
    render(<App client={core} />);

    await user.type(await screen.findByLabelText("Activation code"), CODE);
    await user.click(screen.getByRole("button", { name: "Activate" }));

    expect(await screen.findByRole("navigation", { name: "Primary" })).toBeInTheDocument();
    expect(core.betaToken).toBe(CODE);
  });
});

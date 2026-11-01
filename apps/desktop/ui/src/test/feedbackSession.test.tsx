import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { StrictMode } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { CortexClient } from "../api/client";
import { FeedbackSessionProvider, useFeedbackSession } from "../feedback/FeedbackSession";
import * as beta from "../feedback/betaFeedback";
import { FakeCore } from "./fakeCore";

// Each launch is a fresh window with a fresh FakeCore: what the Core keeps (feedbackSubmitted) survives it,
// what it only answers for the launch (feedbackDue, asked once) does not.

vi.mock("../feedback/betaFeedback", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../feedback/betaFeedback")>()),
  currentVersion: vi.fn(async () => "0.2.0"),
  submitFeedback: vi.fn(async () => ({ kind: "sent" }) as beta.FeedbackOutcome),
}));

const submit = vi.mocked(beta.submitFeedback);

function OpenFeedback() {
  const { openFeedback } = useFeedbackSession();
  return (
    <button type="button" onClick={openFeedback}>
      Open feedback
    </button>
  );
}

function launch(core: FakeCore, options: { strict?: boolean } = {}) {
  const client: CortexClient = core;
  const tree = (
    <FeedbackSessionProvider client={client}>
      <OpenFeedback />
    </FeedbackSessionProvider>
  );
  return render(options.strict ? <StrictMode>{tree}</StrictMode> : tree);
}

const invitation = () => screen.queryByRole("complementary");
const dialog = () => screen.queryByRole("dialog", { name: "Send feedback" });

/** Lets the Core's answer to the once-per-launch question land, so an absence means no answer said yes. */
async function settle() {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
}

async function sendFromDialog(user: ReturnType<typeof userEvent.setup>, text: string) {
  await user.type(screen.getByLabelText("Description"), text);
  await user.click(screen.getByRole("button", { name: "Send feedback" }));
}

describe("FeedbackSessionProvider", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    submit.mockResolvedValue({ kind: "sent" });
  });

  it("invites no one on the first launch", async () => {
    const core = new FakeCore();
    const asked = vi.spyOn(core, "feedbackInvitationDue");

    launch(core);

    expect(asked).toHaveBeenCalledTimes(1);
    await settle();
    expect(invitation()).toBeNull();
  });

  it("invites on a later launch, and Maybe later hides it for the rest of that launch", async () => {
    const core = new FakeCore();
    core.feedbackDue = true;
    const { unmount } = launch(core);
    await clickButton("Maybe later");
    expect(invitation()).toBeNull();

    // A window remount in the same launch (a workspace switch) does not bring it back.
    unmount();
    launch(core);
    await settle();
    expect(invitation()).toBeNull();
  });

  it("a dismissed invitation is not a submission: the next launch invites again", async () => {
    const first = new FakeCore();
    first.feedbackDue = true;
    const { unmount } = launch(first);
    await clickButton("Maybe later");
    unmount();

    const nextLaunch = new FakeCore();
    nextLaunch.feedbackDue = true;
    launch(nextLaunch);

    expect(await screen.findByRole("complementary")).toBeInTheDocument();
  });

  it("a confirmed submission is recorded and the invitation never returns", async () => {
    const core = new FakeCore();
    core.feedbackDue = true;
    const record = vi.spyOn(core, "recordFeedbackSubmitted");
    const user = userEvent.setup();
    launch(core);

    await user.click(await screen.findByRole("button", { name: "Send feedback" }));
    expect(invitation()).toBeNull();
    expect(dialog()).toBeInTheDocument();
    await sendFromDialog(user, "Crash on save.");

    await screen.findByText("Thank you. Your feedback was sent.");
    await waitFor(() => expect(record).toHaveBeenCalledTimes(1));

    // The Core kept the submission across the restart.
    const nextLaunch = new FakeCore();
    nextLaunch.feedbackDue = true;
    nextLaunch.feedbackSubmitted = true;
    launch(nextLaunch);
    await settle();
    expect(invitation()).toBeNull();
  });

  it("a failed submission records nothing, so the next launch still invites", async () => {
    submit.mockResolvedValue({ kind: "unauthorized" });
    const core = new FakeCore();
    core.feedbackDue = true;
    const record = vi.spyOn(core, "recordFeedbackSubmitted");
    const user = userEvent.setup();
    launch(core);

    await user.click(await screen.findByRole("button", { name: "Send feedback" }));
    await sendFromDialog(user, "Crash on save.");

    expect(await screen.findByRole("alert")).toHaveTextContent("could not be verified");
    expect(record).not.toHaveBeenCalled();

    const nextLaunch = new FakeCore();
    nextLaunch.feedbackDue = true;
    launch(nextLaunch);
    expect(await screen.findByRole("complementary")).toBeInTheDocument();
  });

  it("asks once and shows one invitation under StrictMode's doubled effects", async () => {
    const core = new FakeCore();
    core.feedbackDue = true;
    const asked = vi.spyOn(core, "feedbackInvitationDue");

    launch(core, { strict: true });

    expect(await screen.findByRole("complementary")).toBeInTheDocument();
    expect(screen.getAllByRole("complementary")).toHaveLength(1);
    expect(asked).toHaveBeenCalledTimes(1);
  });

  it("the form stays available after the invitation is off", async () => {
    const core = new FakeCore();
    core.feedbackSubmitted = true;
    const user = userEvent.setup();
    launch(core);

    await user.click(screen.getByRole("button", { name: "Open feedback" }));

    expect(dialog()).toBeInTheDocument();
    await settle();
    expect(invitation()).toBeNull();
  });
});

async function clickButton(name: string) {
  await userEvent.setup().click(await screen.findByRole("button", { name }));
}

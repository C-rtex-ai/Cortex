import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";

import { FeedbackDialog } from "../feedback/FeedbackDialog";
import * as beta from "../feedback/betaFeedback";
import { FakeCore } from "./fakeCore";

vi.mock("../feedback/betaFeedback", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../feedback/betaFeedback")>()),
  currentVersion: vi.fn(async () => "0.2.0"),
  submitFeedback: vi.fn(),
}));

const TOKEN = "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789_-abcde";
const submit = vi.mocked(beta.submitFeedback);

function renderDialog({ token = TOKEN }: { token?: string | null } = {}) {
  const core = new FakeCore();
  core.betaToken = token;
  const onClose = vi.fn();
  const onSent = vi.fn();
  render(<FeedbackDialog client={core} onClose={onClose} onSent={onSent} />);
  return { onClose, onSent, user: userEvent.setup() };
}

const sendButton = () => screen.getByRole("button", { name: "Send feedback" });
const description = () => screen.getByLabelText("Description") as HTMLTextAreaElement;

describe("FeedbackDialog", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    submit.mockResolvedValue({ kind: "sent" });
  });

  it("refuses an empty description before any request", async () => {
    const { user } = renderDialog();

    await user.click(sendButton());

    expect(await screen.findByRole("alert")).toHaveTextContent("Write what you want us to know before sending.");
    expect(submit).not.toHaveBeenCalled();
  });

  it("refuses a description over the limit before any request", async () => {
    const { user } = renderDialog();
    await user.click(description());
    // Typing 4,001 characters one by one would be slow; the paste is what the form reads.
    await user.paste("x".repeat(beta.FEEDBACK_MESSAGE_LIMIT + 1));

    await user.click(sendButton());

    expect(await screen.findByRole("alert")).toHaveTextContent("Keep it to 4,000 characters or fewer.");
    expect(submit).not.toHaveBeenCalled();
  });

  it("sends the category and the description with the install's code, then clears the form and confirms", async () => {
    const { user, onSent } = renderDialog();
    await user.selectOptions(screen.getByLabelText("Category"), "feature_request");
    await user.type(description(), "  Please add a dark theme.  ");

    await user.click(sendButton());

    expect(await screen.findByText("Thank you. Your feedback was sent.")).toBeInTheDocument();
    expect(submit).toHaveBeenCalledWith(
      expect.objectContaining({
        token: TOKEN,
        appVersion: "0.2.0",
        draft: { category: "feature_request", message: "  Please add a dark theme.  " },
      }),
    );
    expect(onSent).toHaveBeenCalledTimes(1);
    expect(screen.queryByLabelText("Description")).not.toBeInTheDocument();
  });

  it("keeps the message and says why when the install has no activation code", async () => {
    const { user, onSent } = renderDialog({ token: null });
    await user.type(description(), "Crash on save.");

    await user.click(sendButton());

    expect(await screen.findByRole("alert")).toHaveTextContent("could not be verified");
    expect(description().value).toBe("Crash on save.");
    expect(submit).not.toHaveBeenCalled();
    expect(onSent).not.toHaveBeenCalled();
  });

  it("lets the person send again after an unreachable service, without retyping", async () => {
    submit.mockResolvedValueOnce({ kind: "unreachable" }).mockResolvedValueOnce({ kind: "sent" });
    const { user } = renderDialog();
    await user.type(description(), "Crash on save.");

    await user.click(sendButton());
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not reach the feedback service");
    expect(description().value).toBe("Crash on save.");

    await user.click(sendButton());
    expect(await screen.findByText("Thank you. Your feedback was sent.")).toBeInTheDocument();
    expect(submit).toHaveBeenCalledTimes(2);
  });

  it("says how long to wait after a rate limit, and keeps the message", async () => {
    submit.mockResolvedValue({ kind: "rate_limited", retryAfterSeconds: 1800 });
    const { user } = renderDialog();
    await user.type(description(), "Crash on save.");

    await user.click(sendButton());

    expect(await screen.findByRole("alert")).toHaveTextContent("Try again in about 30 minutes.");
    expect(description().value).toBe("Crash on save.");
  });

  it("says in words when the service refuses, and keeps the message", async () => {
    submit.mockResolvedValue({ kind: "server" });
    const { user } = renderDialog();
    await user.type(description(), "Crash on save.");

    await user.click(sendButton());

    expect(await screen.findByRole("alert")).toHaveTextContent("could not take it right now");
    expect(description().value).toBe("Crash on save.");
  });

  it("shows that it is sending and cannot be sent twice", async () => {
    let answer: (outcome: beta.FeedbackOutcome) => void = () => undefined;
    submit.mockReturnValueOnce(new Promise((resolve) => (answer = resolve)));
    const { user } = renderDialog();
    await user.type(description(), "Crash on save.");

    await user.click(sendButton());
    const sending = await screen.findByRole("button", { name: "Sending…" });
    expect(sending).toBeDisabled();
    expect(description()).toBeDisabled();
    await user.click(sending);
    expect(submit).toHaveBeenCalledTimes(1);

    answer({ kind: "sent" });
    await waitFor(() => expect(screen.getByText("Thank you. Your feedback was sent.")).toBeInTheDocument());
  });

  it("closes through Cancel without sending anything", async () => {
    const { user, onClose } = renderDialog();

    await user.click(screen.getByRole("button", { name: "Cancel" }));

    expect(onClose).toHaveBeenCalledTimes(1);
    expect(submit).not.toHaveBeenCalled();
  });
});

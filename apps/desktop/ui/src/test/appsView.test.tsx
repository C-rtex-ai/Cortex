import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import { tauriClient } from "../api/tauriClient";
import { AppsView } from "../components/AppsView";

vi.mock("../api/tauriClient", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../api/tauriClient")>()),
  tauriClient: { openDownloadUrl: vi.fn(), betaAccessToken: vi.fn() },
}));

const openDownloadUrl = vi.mocked(tauriClient.openDownloadUrl);
const betaAccessToken = vi.mocked(tauriClient.betaAccessToken);

const card = (name: string) => within(screen.getByRole("heading", { name }).closest("article") as HTMLElement);

describe("Apps", () => {
  it("shows each app with its version, channel and an Install action", () => {
    render(<AppsView />);

    expect(card("MyCortex").getByText("Beta access")).toBeInTheDocument();
    expect(card("Cortex-Edit").getByText("Public download")).toBeInTheDocument();
    for (const name of ["MyCortex", "Cortex-Edit"]) {
      expect(card(name).getByText("v0.1.0")).toBeInTheDocument();
      expect(card(name).getByText("Ready")).toBeInTheDocument();
      expect(card(name).getByRole("button", { name: "Install" })).toBeEnabled();
    }
  });

  it("opens the installer, and holds the other cards until it has opened", async () => {
    let opened!: () => void;
    openDownloadUrl.mockReturnValueOnce(new Promise<void>((resolve) => (opened = resolve)));
    render(<AppsView />);

    await userEvent.setup().click(card("Cortex-Edit").getByRole("button", { name: "Install" }));

    expect(openDownloadUrl).toHaveBeenCalledWith(expect.stringContaining("Cortex-Edit.Setup"));
    expect(card("Cortex-Edit").getByText("Opening installer")).toBeInTheDocument();
    expect(card("Cortex-Edit").getByRole("button", { name: "Opening" })).toBeDisabled();
    expect(card("MyCortex").getByText("Waiting")).toBeInTheDocument();
    expect(card("MyCortex").getByRole("button", { name: "Install" })).toBeDisabled();

    opened();
    await waitFor(() => expect(card("Cortex-Edit").getByRole("button", { name: "Install" })).toBeEnabled());
    expect(card("MyCortex").getByRole("button", { name: "Install" })).toBeEnabled();
  });

  it("explains a failure on the card and offers to try again", async () => {
    betaAccessToken.mockResolvedValueOnce(null);
    render(<AppsView />);

    await userEvent.setup().click(card("MyCortex").getByRole("button", { name: "Install" }));

    expect(await card("MyCortex").findByRole("alert")).toHaveTextContent("Beta access is not activated on this install.");
    expect(card("MyCortex").getByText("Failed")).toBeInTheDocument();
    expect(card("MyCortex").getByRole("button", { name: "Try again" })).toBeEnabled();
  });
});

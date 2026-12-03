import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import { ErrorBoundary } from "../components/ErrorBoundary";

function Broken(): never {
  throw new Error("render failed");
}

describe("ErrorBoundary", () => {
  it("shows what it wraps while it renders", () => {
    render(
      <ErrorBoundary>
        <p>All good</p>
      </ErrorBoundary>,
    );
    expect(screen.getByText("All good")).toBeInTheDocument();
  });

  // QA R-01: a render that throws blanked the whole window until a restart.
  it("replaces a page that throws with a way back", () => {
    const quiet = vi.spyOn(console, "error").mockImplementation(() => {});
    render(
      <ErrorBoundary>
        <Broken />
      </ErrorBoundary>,
    );
    expect(screen.getByRole("alert")).toHaveTextContent("This window stopped working");
    expect(screen.getByText("render failed")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Reload the window" })).toBeEnabled();
    quiet.mockRestore();
  });
});

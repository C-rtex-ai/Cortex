import { describe, expect, it } from "vitest";
import { applyTax } from "../src/invoices/tax";

describe("applyTax", () => {
  it("adds the regional rate", () => {
    expect(applyTax(10_000, "EU-DE")).toBe(11_900);
    expect(applyTax(10_000, "UK")).toBe(12_000);
  });

  it("rejects an unknown region", () => {
    expect(() => applyTax(100, "US-CA")).toThrow("no tax rule");
  });
});

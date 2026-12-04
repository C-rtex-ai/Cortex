import { describe, expect, it } from "vitest";

import { clock, encodeWav } from "../audio";

describe("audio helpers (WIT-48)", () => {
  it("encodes samples as the 16 kHz mono 16-bit PCM WAV the Core accepts", () => {
    const wav = encodeWav(new Float32Array([0, 1, -1, 2]), 16_000);
    const view = new DataView(wav.buffer);
    const text = (at: number) => String.fromCharCode(...wav.slice(at, at + 4));

    expect([text(0), text(8), text(12), text(36)]).toEqual(["RIFF", "WAVE", "fmt ", "data"]);
    expect(view.getUint16(20, true)).toBe(1);
    expect(view.getUint16(22, true)).toBe(1);
    expect(view.getUint32(24, true)).toBe(16_000);
    expect(view.getUint16(34, true)).toBe(16);
    expect(view.getUint32(40, true)).toBe(8);
    // Out-of-range samples are clamped.
    expect([0, 1, 2, 3].map((index) => view.getInt16(44 + index * 2, true))).toEqual([0, 32767, -32768, 32767]);
  });

  it("writes lengths as minutes and seconds", () => {
    expect([clock(0), clock(4_200), clock(65_000), clock(180_000)]).toEqual(["0:00", "0:04", "1:05", "3:00"]);
  });
});

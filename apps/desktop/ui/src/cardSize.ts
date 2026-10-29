import type { PreferencesDto } from "./api/types";

/** The Agent card sizes the Settings page offers, in CSS pixels; the Core keeps the same ranges. */
export const CARD_WIDTH = { min: 280, max: 800, default: 320 } as const;
export const CARD_HEIGHT = { min: 220, max: 800, default: 300 } as const;

export interface CardSize {
  width: number;
  height: number;
}

export const DEFAULT_CARD_SIZE: CardSize = { width: CARD_WIDTH.default, height: CARD_HEIGHT.default };

function within(value: number, range: { min: number; max: number }): number {
  return Math.round(Math.min(range.max, Math.max(range.min, value)));
}

/** The size with each side kept inside the range the Settings page offers. */
export function clampCardSize(size: CardSize): CardSize {
  return { width: within(size.width, CARD_WIDTH), height: within(size.height, CARD_HEIGHT) };
}

/** The saved size, or the default one while the preferences are not read yet. */
export function cardSizeOf(preferences: PreferencesDto | null): CardSize {
  return preferences ? { width: preferences.card_width, height: preferences.card_height } : DEFAULT_CARD_SIZE;
}

/** The size the two Settings fields spell, or `null` unless both are whole numbers in their range. */
export function readCardSize(width: string, height: string): CardSize | null {
  const inRange = (text: string, range: { min: number; max: number }) => {
    const value = Number(text);
    return Number.isInteger(value) && value >= range.min && value <= range.max;
  };
  if (!inRange(width, CARD_WIDTH) || !inRange(height, CARD_HEIGHT)) return null;
  return { width: Number(width), height: Number(height) };
}

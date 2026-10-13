export interface TaxRule {
  region: string;
  rate: number; // 0.2 means 20%
}

export const RULES: TaxRule[] = [
  { region: "EU-DE", rate: 0.19 },
  { region: "EU-FR", rate: 0.2 },
  { region: "UK", rate: 0.2 },
];

export function rateFor(region: string): number {
  const rule = RULES.find((r) => r.region === region);
  if (!rule) throw new Error(`no tax rule for ${region}`);
  return rule.rate;
}

/** Adds tax to an amount in cents. Rounds half up. */
export function applyTax(amountCents: number, region: string): number {
  return Math.round(amountCents * (1 + rateFor(region)));
}

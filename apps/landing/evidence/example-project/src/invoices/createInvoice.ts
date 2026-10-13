import { applyTax } from "./tax";
import { db } from "../db";

export interface LineItem {
  sku: string;
  quantity: number;
  unitCents: number;
}

export interface Invoice {
  id: string;
  customerId: string;
  region: string;
  subtotalCents: number;
  totalCents: number;
}

export async function createInvoice(customerId: string, region: string, items: LineItem[]): Promise<Invoice> {
  const subtotalCents = items.reduce((sum, item) => sum + item.quantity * item.unitCents, 0);
  const invoice: Invoice = {
    id: crypto.randomUUID(),
    customerId,
    region,
    subtotalCents,
    totalCents: applyTax(subtotalCents, region),
  };
  await db.invoices.insert(invoice);
  return invoice;
}

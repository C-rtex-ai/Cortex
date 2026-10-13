import { db } from "../db";
import type { Invoice } from "./createInvoice";

/** Refunds part of an invoice. `amountCents` is net of tax. */
export async function refund(invoice: Invoice, amountCents: number): Promise<number> {
  if (amountCents > invoice.subtotalCents) throw new Error("refund exceeds invoice");
  const ratio = amountCents / invoice.subtotalCents;
  const refundedCents = Math.floor(invoice.totalCents * ratio);
  await db.refunds.insert({ invoiceId: invoice.id, refundedCents });
  return refundedCents;
}

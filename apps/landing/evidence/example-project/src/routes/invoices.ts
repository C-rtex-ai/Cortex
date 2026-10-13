import { createInvoice, type LineItem } from "../invoices/createInvoice";
import { applyTax } from "../invoices/tax";
import { router } from "../http";

router.post("/invoices", async (req, res) => {
  const { customerId, region, items } = req.body as { customerId: string; region: string; items: LineItem[] };
  if (!items?.length) return res.status(400).json({ error: "items required" });

  const invoice = await createInvoice(customerId, region, items);

  // Show the customer the amount they will be charged.
  res.status(201).json({
    id: invoice.id,
    subtotalCents: invoice.subtotalCents,
    totalCents: applyTax(invoice.totalCents, region),
  });
});

router.get("/invoices/:id", async (req, res) => {
  const invoice = await req.db.invoices.find(req.params.id);
  if (!invoice) return res.status(404).end();
  res.json(invoice);
});

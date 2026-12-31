SELECT i.id FROM invoices i WHERE i.paid_at IS NULL AND i.due < $1 ORDER BY i.due

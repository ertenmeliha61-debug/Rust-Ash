-- Who has bought the most, and what they liked best.
WITH bought AS (
    SELECT o.customer_id, i.product_id, sum(i.quantity * i.unit_price) AS amount
    FROM orders o
    JOIN order_items i ON i.order_id = o.id
    WHERE o.status <> 'cancelled'
      AND o.placed_at > now() - make_interval(days => $1)
    GROUP BY o.customer_id, i.product_id
),
favourite AS (
    SELECT DISTINCT ON (customer_id) customer_id, product_id
    FROM bought
    ORDER BY customer_id, amount DESC
)
SELECT c.name, sum(b.amount)::float8 AS spent, p.name AS favourite
FROM bought b
JOIN customers c ON c.id = b.customer_id
LEFT JOIN favourite f ON f.customer_id = b.customer_id
LEFT JOIN products p ON p.id = f.product_id
WHERE c.id NOT IN (SELECT customer_id FROM blocked_customers)
GROUP BY c.name, p.name
HAVING sum(b.amount) >= $2::float8
ORDER BY spent DESC
LIMIT 10

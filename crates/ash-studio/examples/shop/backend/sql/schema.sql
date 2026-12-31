-- The tables of the database for reports. The shop itself keeps everything in memory.
CREATE TABLE customers (id text PRIMARY KEY, name text NOT NULL);
CREATE TABLE blocked_customers (customer_id text NOT NULL);
CREATE TABLE products (id text PRIMARY KEY, name text NOT NULL, sold bigint NOT NULL DEFAULT 0);
CREATE TABLE orders (
    id text PRIMARY KEY, customer_id text NOT NULL, status text NOT NULL, placed_at timestamptz NOT NULL
);
CREATE TABLE order_items (
    order_id text NOT NULL, product_id text NOT NULL, quantity bigint NOT NULL, unit_price numeric NOT NULL
);
CREATE TABLE carts (customer_id text NOT NULL, updated_at timestamptz NOT NULL);
CREATE TABLE months (month date PRIMARY KEY, closed_at timestamptz);
CREATE TABLE monthly_sales (
    month date, product_id text, quantity numeric NOT NULL, amount numeric NOT NULL, PRIMARY KEY (month, product_id)
);

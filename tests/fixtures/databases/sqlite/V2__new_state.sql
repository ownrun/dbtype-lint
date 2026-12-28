-- SQLite cannot change a rule, so the table is built again.
PRAGMA foreign_keys = OFF;
CREATE TABLE orders_new (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  state TEXT NOT NULL CHECK (state IN ('new', 'paid', 'sent')),
  size TEXT COLLATE NOCASE NOT NULL CHECK (size IN ('Small', 'Large')),
  paid INTEGER NOT NULL DEFAULT 0 CHECK (paid IN (0, 1))
);
INSERT INTO orders_new SELECT * FROM orders;
DROP TABLE orders;
ALTER TABLE orders_new RENAME TO orders;
PRAGMA foreign_keys = ON;

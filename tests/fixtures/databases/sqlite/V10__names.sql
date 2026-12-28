ALTER TABLE orders RENAME COLUMN state TO status;
ALTER TABLE orders RENAME paid TO is_paid;
ALTER TABLE orders ADD COLUMN color TEXT NOT NULL DEFAULT 'red' CHECK (color IN ('red', 'green'));

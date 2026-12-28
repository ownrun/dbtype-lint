CREATE TABLE [orders] (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  state TEXT NOT NULL DEFAULT "new" CHECK (state IN ("new", 'paid')),
  `size` VARCHAR(10) COLLATE NOCASE NOT NULL CHECK (size IN ('Small', 'Large')),
  paid UNSIGNED INT NOT NULL DEFAULT 0 CHECK (paid IN (0, 1))
);
CREATE TRIGGER paid_once AFTER UPDATE ON orders BEGIN
  UPDATE orders SET paid = 1 WHERE id = NEW.id;
  SELECT 'a;b';
END;

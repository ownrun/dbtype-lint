-- The first is about `size`.
ALTER TABLE orders DROP CHECK orders_chk_1;
ALTER TABLE orders
  DROP CHECK orders_chk_2,
  CHANGE COLUMN state status ENUM('new', 'paid', 'sent') NOT NULL DEFAULT 'new' AFTER id,
  RENAME COLUMN paid TO is_paid,
  ADD CONSTRAINT sizes CHECK (size IN ('small', 'large')),
  DROP KEY by_state;
ALTER TABLE orders ADD CHECK (is_paid IN (0, 1));

-- Only the first time.
SET @change = (SELECT IF(
  (SELECT COUNT(*) FROM information_schema.columns
   WHERE table_schema = DATABASE() AND table_name = 'orders' AND column_name = 'color') > 0,
  'SELECT 1',
  'ALTER TABLE orders ADD COLUMN color VARCHAR(10) NOT NULL CHECK (color IN (''red'', ''green''))'
));
PREPARE change_it FROM @change;
EXECUTE change_it;
DEALLOCATE PREPARE change_it;

-- migrate:up
CREATE TYPE tool AS ENUM ('saw', 'axe');
-- migrate:down
DROP TYPE tool;

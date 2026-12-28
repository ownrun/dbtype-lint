CREATE TYPE app.status AS ENUM ('new', 'paid', 'sent');
CREATE TABLE app.orders (
	id UUID NOT NULL DEFAULT gen_random_uuid(),
	status app.status NOT NULL,
	kind STRING NOT NULL,
	code STRING(5) NULL,
	amount INT8 NULL,
	small INT2 NULL,
	whole INT4 NULL,
	data BYTES NULL,
	remark STRING NULL,
	color STRING NULL,
	CONSTRAINT orders_pkey PRIMARY KEY (id ASC),
	INDEX by_kind (kind ASC) STORING (remark),
	UNIQUE INDEX by_code (code DESC),
	FAMILY "primary" (id, status, kind, color),
	FAMILY others (code, amount, small, whole, data, remark),
	CONSTRAINT check_kind CHECK (kind != 'c':::STRING),
	CONSTRAINT check_code CHECK (code ~ '^[a-z]+$':::STRING),
	CONSTRAINT check_amount CHECK (amount BETWEEN 1:::INT8 AND 9:::INT8),
	CONSTRAINT check_color CHECK (color IN ('red':::STRING, 'blue':::STRING))
);
CREATE TABLE public.plains (
	name VARCHAR(9) NULL,
	size INT8 NOT NULL DEFAULT 5:::INT8,
	rowid INT8 NOT VISIBLE NOT NULL DEFAULT unique_rowid(),
	CONSTRAINT plain_pkey PRIMARY KEY (rowid ASC),
	INDEX by_size (size ASC) WHERE size = 5:::INT8,
	CONSTRAINT check_name CHECK (btrim(name) != '':::STRING)
);
CREATE TABLE public.empty_ones (
	id INT8 NOT NULL DEFAULT unique_rowid(),
	a STRING NOT NULL,
	b STRING NULL,
	c STRING NULL,
	CONSTRAINT empty_ones_pkey PRIMARY KEY (id ASC)
);

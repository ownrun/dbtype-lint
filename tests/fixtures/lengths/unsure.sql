-- Compared by its own name.
CREATE DOMAIN short_text AS varchar(20);

CREATE TABLE plans (
    id bigint PRIMARY KEY,
    -- Two types are for this table, and only one of them allows more.
    code varchar(20) NOT NULL,
    state varchar(5) NOT NULL,
    one varchar(1) NOT NULL,
    short short_text NOT NULL,
    -- The rule is compared as a whole, so this is one finding and not two.
    slug varchar(20) NOT NULL CHECK (slug <> ''),
    -- These have no length that counts.
    body text NOT NULL,
    fixed char(20) NOT NULL,
    tags varchar(20)[] NOT NULL,
    made varchar(20) GENERATED ALWAYS AS (upper(code)) STORED,
    -- The limit is far too large to try every length.
    huge varchar(20) NOT NULL,
    -- These have a comment, one here and one in the code.
    -- dbtype-lint: ignore text-length the form is checked before
    old varchar(20) NOT NULL,
    older varchar(20) NOT NULL,
    -- The file for `--known` names its type.
    linked varchar(20) NOT NULL
);

CREATE TABLE a.twins (id bigint PRIMARY KEY, code varchar(20) NOT NULL);
CREATE TABLE b.twins (id bigint PRIMARY KEY, code varchar(40) NOT NULL);

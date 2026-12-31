-- SQLite: `IN` ignores capitals here, and `GLOB` does not.
CREATE TABLE codes (
    large text COLLATE NOCASE NOT NULL CHECK (large IN ('abc', 'def') AND large NOT GLOB '*[a-z]*'),
    fewer text COLLATE NOCASE NOT NULL CHECK (fewer IN ('abc', 'def') AND fewer NOT GLOB '*[a-z]*'),
    fine text COLLATE NOCASE NOT NULL DEFAULT 'ABC' CHECK (fine IN ('abc', 'def')),
    wrong text COLLATE NOCASE NOT NULL DEFAULT 'ABCD' CHECK (wrong IN ('abc', 'def')),
    counted text COLLATE NOCASE NOT NULL CHECK (counted IN ('a', 'é')),
    exact text NOT NULL DEFAULT 'ABC' CHECK (exact IN ('abc', 'def'))
);

-- SQLite: `IN` ignores capitals here, and `GLOB` does not.
CREATE TABLE codes (
    large text COLLATE NOCASE NOT NULL CHECK (large IN ('abc', 'def') AND large NOT GLOB '*[a-z]*'),
    fewer text COLLATE NOCASE NOT NULL CHECK (fewer IN ('abc', 'def') AND fewer NOT GLOB '*[a-z]*'),
    refused text COLLATE NOCASE NOT NULL CHECK (refused IN ('abc', 'def') AND refused NOT GLOB '*[a-z]*'),
    pattern text COLLATE NOCASE NOT NULL DEFAULT 'New' CHECK (pattern NOT GLOB '*[^a-z]*'),
    accent text COLLATE NOCASE NOT NULL DEFAULT 'É' CHECK (accent IN ('é')),
    twice text COLLATE NOCASE NOT NULL DEFAULT 'Abc' CHECK (twice IN ('abc', 'x') AND twice IN ('ABC', 'y')),
    fine text COLLATE NOCASE NOT NULL DEFAULT 'ABC' CHECK (fine IN ('abc', 'def')),
    wrong text COLLATE NOCASE NOT NULL DEFAULT 'ABCD' CHECK (wrong IN ('abc', 'def')),
    counted text COLLATE NOCASE NOT NULL CHECK (counted IN ('a', 'é')),
    exact text NOT NULL DEFAULT 'ABC' CHECK (exact IN ('abc', 'def'))
);

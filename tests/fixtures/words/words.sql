-- MySQL: `length` counts bytes, and `é` has two.
CREATE TABLE words (
    same varchar(9) COLLATE utf8mb4_bin NOT NULL CHECK (length(same) >= 3 AND same IN ('né', 'abc')),
    more varchar(9) COLLATE utf8mb4_bin NOT NULL CHECK (length(more) >= 4 AND more IN ('abcd', 'béb')),
    code_same varchar(9) COLLATE utf8mb4_bin NOT NULL CHECK (code_same IN ('né', 'abc')),
    code_more varchar(9) COLLATE utf8mb4_bin NOT NULL CHECK (code_more = 'abcd'),
    capitals varchar(9) NOT NULL CHECK (capitals IN ('ABC', 'def') AND regexp_like(capitals, '^[a-z]+$', 'c'))
);

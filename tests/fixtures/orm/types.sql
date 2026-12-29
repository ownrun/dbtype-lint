CREATE TABLE teas (
    id bigint PRIMARY KEY,
    kind text NOT NULL CHECK (kind IN ('B', 'G')),
    shade text NOT NULL CHECK (shade IN ('very_light', 'DARK')),
    sort text NOT NULL CHECK (sort IN ('leaf', 'bag')),
    level integer NOT NULL CHECK (level IN (1, 2)),
    -- The rule and the code are not the same here.
    size text NOT NULL CHECK (size IN ('small', 'large')),
    login text NOT NULL CHECK (login IN ('o_auth', 'password')),
    role text NOT NULL CHECK (role IN ('Admin', 'User')),
    taste text NOT NULL CHECK (taste IN ('sweet', 'bitter')),
    origin text NOT NULL CHECK (origin IN ('china', 'india')),
    grade text NOT NULL CHECK (grade IN ('good', 'best')),
    form text NOT NULL CHECK (form IN ('Loose', 'Pressed'))
);

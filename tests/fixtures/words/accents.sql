-- MySQL takes `é` for `e` and `ß` for `ss`, as far as the collation goes.
CREATE TABLE places (
    same varchar(9) NOT NULL DEFAULT 'cafe' CHECK (same IN ('café', 'straße')),
    fewer varchar(9) NOT NULL DEFAULT 'bar' CHECK (fewer IN ('café', 'bar')),
    other varchar(9) NOT NULL DEFAULT 'дача' CHECK (other IN ('школа', 'дом')),
    exact varchar(9) COLLATE utf8mb4_bin NOT NULL DEFAULT 'cafe' CHECK (exact IN ('café')),
    dots varchar(9) NOT NULL CHECK (dots IN ('wait...') AND char_length(dots) <= 5),
    both_lists varchar(9) NOT NULL DEFAULT 'cafe' CHECK (both_lists IN ('café', 'bar') AND both_lists IN ('cafe', 'bar')),
    half varchar(9) NOT NULL CHECK (half IN ('café')),
    slug varchar(6) NOT NULL CHECK (regexp_like(slug, '^[a-z]+\\z', 'c')),
    spaces varchar(9) COLLATE utf8mb4_unicode_ci NOT NULL DEFAULT 'ecole ' CHECK (spaces IN ('école')),
    number enum('a', 'b') NOT NULL DEFAULT '2',
    no_number enum('10', '20') NOT NULL DEFAULT '3',
    country varchar(3) NOT NULL CHECK (char_length(country) = 3),
    short varchar(9) NOT NULL CHECK (char_length(short) = 2),
    state enum('Open', 'bar') NOT NULL CHECK (state IN ('open', 'bar')),
    place enum('café', 'bar') NOT NULL CHECK (place IN ('cafe', 'bar'))
);

-- MySQL takes `é` for `e` and `ß` for `ss`, as far as the collation goes.
CREATE TABLE places (
    same varchar(9) NOT NULL DEFAULT 'cafe' CHECK (same IN ('café', 'straße')),
    fewer varchar(9) NOT NULL DEFAULT 'bar' CHECK (fewer IN ('café', 'bar')),
    other varchar(9) NOT NULL DEFAULT 'дача' CHECK (other IN ('школа', 'дом')),
    exact varchar(9) COLLATE utf8mb4_bin NOT NULL DEFAULT 'cafe' CHECK (exact IN ('café')),
    dots varchar(9) NOT NULL CHECK (dots IN ('wait...') AND char_length(dots) <= 5)
);

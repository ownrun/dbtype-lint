CREATE TYPE public.order_status AS ENUM ('new', 'paid', 'sent');
CREATE TABLE public.orders (
    id bigint NOT NULL,
    status public.order_status NOT NULL,
    size text NOT NULL CHECK (size IN ('small', 'large')),
    color text NOT NULL CHECK (color IN ('red', 'blue')),
    level integer NOT NULL CHECK (level IN (0, 1, 2)),
    note varchar(5) NOT NULL,
    label varchar(3) NOT NULL,
    flags integer NOT NULL CHECK (flags >= 0),
    source text NOT NULL CHECK (source IN ('web', 'app')),
    kind text NOT NULL CHECK (kind IN ('a', 'b')),
    unit text NOT NULL CHECK (length(unit) <= 2),
    code text NOT NULL CHECK (length(code) <= 2)
);
CREATE TABLE public.user_accounts (
    id bigint NOT NULL,
    role_name text NOT NULL CHECK (role_name IN ('admin', 'member')),
    plan text NOT NULL CHECK ("user_accounts"."plan" IN ('free', 'pro')),
    state text NOT NULL CHECK (state IN ('on', 'off')),
    theme text CHECK (theme IN ('dark', 'light')),
    tier integer NOT NULL CHECK (tier IN (1, 2))
);

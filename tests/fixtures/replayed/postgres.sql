--
-- PostgreSQL database dump
--



SET statement_timeout = 0;
SET lock_timeout = 0;
SET idle_in_transaction_session_timeout = 0;
SET transaction_timeout = 0;
SET client_encoding = 'UTF8';
SET standard_conforming_strings = on;
SELECT pg_catalog.set_config('search_path', '', false);
SET check_function_bodies = false;
SET xmloption = content;
SET client_min_messages = warning;
SET row_security = off;

--
-- Name: app; Type: SCHEMA; Schema: -; Owner: -
--

CREATE SCHEMA app;


--
-- Name: country; Type: DOMAIN; Schema: app; Owner: -
--

CREATE DOMAIN app.country AS text DEFAULT 'AAA'::text
	CONSTRAINT code_check CHECK ((VALUE <> 'ZZ'::text))
	CONSTRAINT three CHECK ((VALUE ~ '^[A-Z]{3}$'::text));


--
-- Name: feeling; Type: TYPE; Schema: app; Owner: -
--

CREATE TYPE app.feeling AS ENUM (
    'sad',
    'fine',
    'great'
);


--
-- Name: pair; Type: TYPE; Schema: app; Owner: -
--

CREATE TYPE app.pair AS (
	a text,
	b text
);


--
-- Name: level; Type: DOMAIN; Schema: public; Owner: -
--

CREATE DOMAIN public.level AS integer
	CONSTRAINT level_check CHECK (((VALUE >= 1) AND (VALUE <= 5)));


SET default_tablespace = '';

SET default_table_access_method = heap;

--
-- Name: people; Type: TABLE; Schema: app; Owner: -
--

CREATE TABLE app.people (
    id bigint NOT NULL,
    small smallint NOT NULL,
    mood app.feeling DEFAULT 'fine'::app.feeling NOT NULL,
    moods app.feeling[] DEFAULT '{}'::app.feeling[] NOT NULL,
    code app.country,
    role text DEFAULT 'user'::text NOT NULL,
    size character varying(20),
    age smallint,
    boss bigint,
    paint text,
    CONSTRAINT adult CHECK ((age >= 21)),
    CONSTRAINT pair_rule CHECK (((role <> 'admin'::text) OR (age > 20))),
    CONSTRAINT people_paint_check CHECK ((paint = ANY (ARRAY['red'::text, 'blue'::text]))),
    CONSTRAINT users_role_check CHECK ((role = ANY (ARRAY['user'::text, 'admin'::text]))),
    CONSTRAINT users_size_check CHECK (((size)::text <> ''::text))
);


--
-- Name: users_id_seq; Type: SEQUENCE; Schema: app; Owner: -
--

CREATE SEQUENCE app.users_id_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: users_id_seq; Type: SEQUENCE OWNED BY; Schema: app; Owner: -
--

ALTER SEQUENCE app.users_id_seq OWNED BY app.people.id;


--
-- Name: users_small_seq; Type: SEQUENCE; Schema: app; Owner: -
--

CREATE SEQUENCE app.users_small_seq
    AS smallint
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: users_small_seq; Type: SEQUENCE OWNED BY; Schema: app; Owner: -
--

ALTER SEQUENCE app.users_small_seq OWNED BY app.people.small;


--
-- Name: empty_ones; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.empty_ones (
    id integer NOT NULL,
    a text NOT NULL,
    b text,
    k character varying(9) NOT NULL,
    d integer NOT NULL,
    e text NOT NULL,
    f text,
    g integer NOT NULL,
    h text,
    i text DEFAULT 'x'::text NOT NULL,
    j bigint NOT NULL
);


--
-- Name: empty_ones_d_seq; Type: SEQUENCE; Schema: public; Owner: -
--

ALTER TABLE public.empty_ones ALTER COLUMN d ADD GENERATED ALWAYS AS IDENTITY (
    SEQUENCE NAME public.empty_ones_d_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1
);


--
-- Name: empty_ones_id_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.empty_ones_id_seq
    AS integer
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: empty_ones_id_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.empty_ones_id_seq OWNED BY public.empty_ones.id;


--
-- Name: empty_ones_j_seq; Type: SEQUENCE; Schema: public; Owner: -
--

CREATE SEQUENCE public.empty_ones_j_seq
    START WITH 1
    INCREMENT BY 1
    NO MINVALUE
    NO MAXVALUE
    CACHE 1;


--
-- Name: empty_ones_j_seq; Type: SEQUENCE OWNED BY; Schema: public; Owner: -
--

ALTER SEQUENCE public.empty_ones_j_seq OWNED BY public.empty_ones.j;


--
-- Name: fast; Type: TABLE; Schema: public; Owner: -
--

CREATE UNLOGGED TABLE public.fast (
    state text,
    CONSTRAINT fast_state_check CHECK ((state = ANY (ARRAY['on'::text, 'off'::text])))
);


--
-- Name: levels; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.levels (
    level public.level,
    "Order" text,
    CONSTRAINT "levels_Order_check" CHECK (("Order" = ANY (ARRAY['asc'::text, 'desc'::text])))
);


--
-- Name: notes; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.notes (
    kind text NOT NULL,
    text character varying(5),
    CONSTRAINT notes_kind_check CHECK ((kind = ANY (ARRAY['a'::text, 'b'::text])))
);


--
-- Name: parts; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.parts (
    kind text NOT NULL,
    at integer,
    CONSTRAINT parts_kind_check CHECK ((kind = ANY (ARRAY['p'::text, 'q'::text])))
)
PARTITION BY RANGE (at);


--
-- Name: parts_1; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.parts_1 (
    kind text NOT NULL,
    at integer,
    CONSTRAINT parts_kind_check CHECK ((kind = ANY (ARRAY['p'::text, 'q'::text])))
);


--
-- Name: same_name; Type: TABLE; Schema: public; Owner: -
--

CREATE TABLE public.same_name (
    kind text,
    CONSTRAINT notes_kind_check1 CHECK ((kind = 'x'::text))
);


--
-- Name: parts_1; Type: TABLE ATTACH; Schema: public; Owner: -
--

ALTER TABLE ONLY public.parts ATTACH PARTITION public.parts_1 FOR VALUES FROM (0) TO (10);


--
-- Name: people id; Type: DEFAULT; Schema: app; Owner: -
--

ALTER TABLE ONLY app.people ALTER COLUMN id SET DEFAULT nextval('app.users_id_seq'::regclass);


--
-- Name: people small; Type: DEFAULT; Schema: app; Owner: -
--

ALTER TABLE ONLY app.people ALTER COLUMN small SET DEFAULT nextval('app.users_small_seq'::regclass);


--
-- Name: empty_ones id; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.empty_ones ALTER COLUMN id SET DEFAULT nextval('public.empty_ones_id_seq'::regclass);


--
-- Name: empty_ones j; Type: DEFAULT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.empty_ones ALTER COLUMN j SET DEFAULT nextval('public.empty_ones_j_seq'::regclass);


--
-- Name: people users_pkey; Type: CONSTRAINT; Schema: app; Owner: -
--

ALTER TABLE ONLY app.people
    ADD CONSTRAINT users_pkey PRIMARY KEY (id);


--
-- Name: empty_ones empty_ones_pkey; Type: CONSTRAINT; Schema: public; Owner: -
--

ALTER TABLE ONLY public.empty_ones
    ADD CONSTRAINT empty_ones_pkey PRIMARY KEY (e, g);


--
-- Name: by_kind; Type: INDEX; Schema: public; Owner: -
--

CREATE INDEX by_kind ON public.notes USING btree (kind) WHERE (kind = 'a'::text);


--
-- Name: people users_boss_fkey; Type: FK CONSTRAINT; Schema: app; Owner: -
--

ALTER TABLE ONLY app.people
    ADD CONSTRAINT users_boss_fkey FOREIGN KEY (boss) REFERENCES app.people(id);


--
-- PostgreSQL database dump complete
--



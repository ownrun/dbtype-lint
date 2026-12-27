\restrict example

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

CREATE SCHEMA app;

ALTER SCHEMA app OWNER TO app;

CREATE DOMAIN app.field_key AS text
	CONSTRAINT field_key_check CHECK ((VALUE ~ '[^ \u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]'::text))
	CONSTRAINT field_key_check1 CHECK ((VALUE !~ '[[:cntrl:]]'::text));

CREATE DOMAIN app.digest AS bytea
	CONSTRAINT digest_check CHECK ((octet_length(VALUE) = 32));

ALTER DOMAIN app.digest OWNER TO app;

CREATE DOMAIN app.sealed AS bytea
	CONSTRAINT sealed_check CHECK ((octet_length(VALUE) >= 9))
	CONSTRAINT sealed_check1 CHECK ((SUBSTRING(VALUE FROM 1 FOR 1) = '\x02'::bytea));

CREATE DOMAIN app.free_text AS text;

ALTER DOMAIN app.free_text OWNER TO app;

CREATE DOMAIN app.message_id AS bigint
	CONSTRAINT message_id_check CHECK (((VALUE >= 1) AND (VALUE <= '4294967295'::bigint)));

ALTER DOMAIN app.message_id OWNER TO app;

CREATE TYPE app.mood AS ENUM (
    'very-happy',
    'sad'
);

ALTER TYPE app.mood OWNER TO app;

CREATE DOMAIN app.order_code AS character varying(5)
	CONSTRAINT order_code_check CHECK (((VALUE)::text ~ '^[A-Z][0-9]*$'::text));

ALTER DOMAIN app.order_code OWNER TO app;

CREATE DOMAIN app.page_no AS integer
	CONSTRAINT page_no_check CHECK (((VALUE >= '-1'::integer) AND (VALUE <= 100)));

ALTER DOMAIN app.page_no OWNER TO app;

CREATE DOMAIN app.positive AS bigint
	CONSTRAINT positive_check CHECK ((VALUE > 0));

ALTER DOMAIN app.positive OWNER TO app;

CREATE DOMAIN app.role AS text
	CONSTRAINT role_check CHECK ((VALUE = ANY (ARRAY['read'::text, 'read_write'::text])));

ALTER DOMAIN app.role OWNER TO app;

CREATE DOMAIN app.word AS text
	CONSTRAINT word_check CHECK ((VALUE ~ '^[a-z][a-z0-9_]*$'::text));

ALTER DOMAIN app.word OWNER TO app;

CREATE DOMAIN app.store_name AS app.word
	CONSTRAINT store_name_check CHECK ((char_length((VALUE)::text) <= 32))
	CONSTRAINT store_name_check1 CHECK (((VALUE)::text <> 'inline'::text));

ALTER DOMAIN app.store_name OWNER TO app;

CREATE DOMAIN app.title AS text
	CONSTRAINT title_check CHECK (((char_length(VALUE) >= 1) AND (char_length(VALUE) <= 20)))
	CONSTRAINT title_check1 CHECK ((VALUE !~ '[[:cntrl:]]'::text))
	CONSTRAINT title_check2 CHECK ((VALUE !~ '^[ \u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]'::text))
	CONSTRAINT title_check3 CHECK ((VALUE !~ '[ \u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]$'::text));

ALTER DOMAIN app.title OWNER TO app;

CREATE DOMAIN app.host AS text
	CONSTRAINT host_check CHECK (((VALUE = lower(VALUE)) AND (octet_length(VALUE) <= 63)))
	CONSTRAINT host_check1 CHECK ((VALUE ~ '^[A-Za-z0-9.-]+$'::text));
ALTER DOMAIN app.host OWNER TO app;
CREATE DOMAIN app.link AS text
	CONSTRAINT link_check CHECK (((VALUE ~~ 'https://%'::text) AND (VALUE !~~ '% %'::text)));
ALTER DOMAIN app.link OWNER TO app;
CREATE DOMAIN app.maybe_word AS text
	CONSTRAINT maybe_word_check CHECK (((VALUE = ''::text) OR (VALUE ~ '^[a-z]+$'::text)));
ALTER DOMAIN app.maybe_word OWNER TO app;
CREATE DOMAIN app.percent AS smallint
	CONSTRAINT percent_check CHECK (((VALUE <> 13) AND ((VALUE >= 0) AND (VALUE <= 100))));
ALTER DOMAIN app.percent OWNER TO app;
CREATE DOMAIN app.sku AS text
	CONSTRAINT sku_check CHECK ((VALUE ~ '^([A-Z]{2}|X)-[0-9]+$'::text));
ALTER DOMAIN app.sku OWNER TO app;
CREATE DOMAIN app.website AS text
	CONSTRAINT website_check CHECK (((char_length(VALUE) >= 1) AND (char_length(VALUE) <= 200)));
ALTER DOMAIN app.website OWNER TO app;

CREATE DOMAIN app.event AS text
	CONSTRAINT event_check CHECK ((VALUE = ANY (ARRAY['log_in'::text, 'log_out'::text])));
ALTER DOMAIN app.event OWNER TO app;
CREATE DOMAIN app.media_type AS text
	CONSTRAINT media_type_check CHECK ((char_length(VALUE) <= 40))
	CONSTRAINT media_type_check1 CHECK ((VALUE ~ '^[a-z][a-z.+-]*/[a-z0-9][a-z0-9.+-]*$'::text));
CREATE DOMAIN app.address AS text
	CONSTRAINT address_check CHECK ((VALUE ~ '^[^@]+@[^@]+$'::text))
	CONSTRAINT address_check1 CHECK ((VALUE !~ '[ \u0001-\u001f\u007f-\u009f]'::text));
CREATE DOMAIN app.folder AS text
	CONSTRAINT folder_check CHECK ((VALUE ~ '^[^ \u0009-\u000d\u0085\u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]'::text))
	CONSTRAINT folder_check1 CHECK ((VALUE ~ '[^ \u0009-\u000d\u0085\u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]$'::text))
	CONSTRAINT folder_check2 CHECK (((VALUE = 'INBOX'::text) OR (VALUE !~ '^[Ii][Nn][Bb][Oo][Xx]$'::text)));
CREATE DOMAIN app.key_version AS smallint
	CONSTRAINT key_version_check CHECK ((VALUE = ANY (ARRAY[1, 2])));
CREATE TYPE app.follow_state AS ENUM (
    'Accepted',
    'ApprovalRequired'
);
ALTER TYPE app.follow_state OWNER TO app;
CREATE TYPE app.old_sort AS ENUM (
    'MOST_RECENT',
    'best'
);
ALTER TYPE app.old_sort OWNER TO app;
CREATE TYPE app.plain_name AS ENUM (
    'ReadWrite'
);
ALTER TYPE app.plain_name OWNER TO app;
CREATE TYPE app.sort_type AS ENUM (
    'most_recent',
    'top'
);
ALTER TYPE app.sort_type OWNER TO app;

SET default_tablespace = '';

SET default_table_access_method = heap;

CREATE TABLE app.items (
    code app.order_code NOT NULL,
    store app.store_name NOT NULL,
    title app.title NOT NULL,
    roles app.role[] NOT NULL,
    mood app.mood,
    body app.free_text,
    size app.positive,
    page app.page_no,
    message app.message_id,
    digest app.digest,
    stock integer NOT NULL,
    starts timestamp with time zone,
    ends timestamp with time zone,
    CONSTRAINT items_check CHECK ((starts < ends)),
    CONSTRAINT items_ends_check CHECK ((ends > '-infinity'::timestamp with time zone)),
    CONSTRAINT items_roles_check CHECK ((cardinality(roles) < 5))
);

ALTER TABLE app.items OWNER TO app;

\unrestrict example

CREATE TYPE size AS ENUM ('SMALL', 'LARGE');
CREATE TYPE state AS ENUM ('open', 'closed');
CREATE TYPE span AS ENUM ('1m', 'day');
CREATE TYPE helped AS ENUM ('small', 'large');
CREATE TYPE place AS ENUM ('home', 'work');
CREATE TYPE rank AS ENUM ('1', '2');
CREATE TYPE week_day AS ENUM ('MON', 'TUE');
CREATE TYPE mode AS ENUM ('ON', 'OFF');
CREATE TYPE made AS ENUM ('a', 'b');
CREATE TABLE app.orders (
  id bigint PRIMARY KEY,
  size size NOT NULL,
  state text NOT NULL CHECK (state IN ('new', 'paid')),
  nested text NOT NULL CHECK (nested IN ('DRAFT', 'SENT')),
  code text NOT NULL CHECK (code IN ('x', 'y')),
  auto text NOT NULL CHECK (auto IN ('S', 'L')),
  other text NOT NULL CHECK (other IN ('NEW', 'OLD')),
  helped helped NOT NULL,
  made made NOT NULL,
  span span NOT NULL,
  places place[],
  rank rank,
  day week_day,
  mode mode,
  user_id bigint,
  "order" bigint,
  _order__token text
);
CREATE TABLE old.orders (id bigint PRIMARY KEY, size text NOT NULL CHECK (size IN ('BIG', 'TINY')));
CREATE TABLE public.users (id bigint PRIMARY KEY);
CREATE TABLE person (id bigint PRIMARY KEY, created_at text NOT NULL);
CREATE TABLE engineer (id bigint PRIMARY KEY, skill text);
CREATE TABLE content (id bigint PRIMARY KEY, title text);
CREATE TABLE post (id bigint PRIMARY KEY, body text);
CREATE TABLE parent (id bigint PRIMARY KEY, about text);
CREATE TABLE child (id bigint PRIMARY KEY, name text);
CREATE TABLE diamond (id bigint PRIMARY KEY, name text);

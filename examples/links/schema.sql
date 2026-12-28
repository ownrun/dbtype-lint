CREATE TABLE emails (
  id bigint PRIMARY KEY,
  reason text NOT NULL CHECK (reason IN ('welcome', 'receipt')),
  language text NOT NULL CHECK (language IN ('en', 'de')),
  body text NOT NULL
);

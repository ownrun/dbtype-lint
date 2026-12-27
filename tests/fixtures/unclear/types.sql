-- Every rule here differs from the Rust type that is easy to take for its partner.
CREATE TABLE app.accounts (state text CHECK (state IN ('on')));
CREATE TABLE app.badges (state text CHECK (state IN ('on')));
CREATE TABLE app.cards (level text CHECK (level IN ('on')));
CREATE TABLE app.drafts (state text CHECK (state IN ('on')), other text CHECK (other <> ''));
CREATE TABLE app.events (state text CHECK (state IN ('on')));
CREATE TABLE old.events (state text CHECK (state IN ('on')));
CREATE TABLE app.files (state text CHECK (state IN ('on')));
CREATE TABLE app.games (state integer CHECK (state IN (0, 1)));
CREATE TABLE app.hints (state text CHECK (state IN ('on')));
CREATE TABLE app.items (state text CHECK (state IN ('on')));
CREATE TABLE app.jobs (state text CHECK (state IN ('on')));
CREATE TABLE app.keys (state text CHECK (state = upper(state)));
CREATE TABLE app.links (state citext CHECK (state IN ('on')));
CREATE TABLE app.maps (state text CHECK (state IN ('on')));
CREATE TABLE app.notes (state text);
CREATE TABLE app.orders (phase text CHECK (phase IN ('queued', 'done')));
CREATE TABLE app.pages (state text CHECK (state IN ('on')), parts text CHECK (parts <> ''), rest text CHECK (rest <> ''));
CREATE TABLE app.queues (state text CHECK (state IN ('on')));

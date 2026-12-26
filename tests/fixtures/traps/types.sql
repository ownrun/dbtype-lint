-- Pairs that look equal but are not, and rules that are easy to skip in silence.
CREATE DOMAIN app.short AS text CHECK (char_length(VALUE) <= 100);
CREATE DOMAIN app.twice AS text CHECK (char_length(VALUE) <= 9);
CREATE DOMAIN app.used_up AS text CHECK (VALUE ~ '^[a-z]*$');
CREATE DOMAIN app.from_number AS bigint CHECK (VALUE BETWEEN 0 AND 4294967295);
CREATE DOMAIN app.other_field AS text;
CREATE DOMAIN app.state AS text CHECK (VALUE IN ('on', 'OFF'));
CREATE DOMAIN app.split_name AS text CHECK (VALUE IN ('on', 'off'));
CREATE DOMAIN app.dotted AS text CHECK (VALUE IN ('session.login'));
CREATE DOMAIN app.open_field AS text CHECK (char_length(VALUE) <= 9);
CREATE DOMAIN app.open_json AS text CHECK (char_length(VALUE) <= 9);
CREATE DOMAIN app.back_door AS text CHECK (char_length(VALUE) <= 9);
CREATE DOMAIN app.bad_default AS text CHECK (VALUE <> '');
CREATE DOMAIN app.padded AS char(3);
CREATE DOMAIN app.gone AS text CHECK (VALUE <> '');
CREATE DOMAIN app.kind AS text;
CREATE DOMAIN other.kind AS text;
CREATE UNLOGGED TABLE app.fast (word text CHECK (word <> ''));
CREATE TABLE app.items (
  ignores_case citext,
  Named text,
  tags text[],
  place geometry,
  which kind,
  code app.bad_default DEFAULT '',
  mime text DEFAULT '' CHECK (mime ~ '/'),
  CHECK (NAMED <> '')
);
DROP DOMAIN app.gone;
CREATE DOMAIN app.json_only AS text CHECK (VALUE IN ('on', 'off'));
CREATE DOMAIN app.as_number AS text CHECK (VALUE IN ('On'));
CREATE DOMAIN app.two_styles AS text CHECK (VALUE IN ('on'));
CREATE DOMAIN app.unclear AS text CHECK (VALUE IN ('a1_b'));
CREATE DOMAIN app.wrong_side AS text CHECK (VALUE ~ '^[a-z]+:[a-z0-9]+$');
CREATE DOMAIN app.other_spelling AS text
  CHECK (VALUE ~ '^[!-~]([ -~]*[!-~])?$') CHECK (VALUE = 'Inbox' OR VALUE !~ '^[Ii][Nn][Bb][Oo][Xx]$');
CREATE DOMAIN app.more_numbers AS smallint CHECK (VALUE IN (1, 2));

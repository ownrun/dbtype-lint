-- The type after the migrations of 2023-04-14, 2023-06-17 and 2023-06-20, from pg_dump.
CREATE TYPE sort_type_enum AS ENUM (
  'Active',
  'Hot',
  'New',
  'Old',
  'TopDay',
  'TopWeek',
  'TopMonth',
  'TopYear',
  'TopAll',
  'MostComments',
  'NewComments',
  'TopHour',
  'TopSixHour',
  'TopTwelveHour',
  'TopThreeMonths',
  'TopSixMonths',
  'TopNineMonths'
);

import type { ColumnType, Generated } from "kysely";

const stateSchema = z.enum(["a", "b"]);
const STATES = stateSchema.options;
const kindEnum = pgEnum("kind", ["a", "b"]);
const MOODS = { First: "a", Second: "b" } as const;

type State = (typeof STATES)[number];
type Kind = (typeof kindEnum.enumValues)[number];
type Mood = (typeof MOODS)[keyof typeof MOODS];

@Entity({ name: "typeorm_rows" })
export class First {
  @Column({ type: "text", name: "state" }) status: State;
  @Column() kind: Kind;
}

@Entity({ tableName: "mikro_rows" })
export class Second {
  state!: State;
}

interface Things {
  state: Generated<State>;
  kind: ColumnType<Kind, string, string>;
  mood: Mood | null;
  amount: bigint;
  is_on: true | false;
}
export interface Database {
  kysely_rows: Things;
}

enum Size {
  A = "a",
  B = "b",
}
export const things = mysqlTable("drizzle_rows", {
  status: mysqlEnum("state", ["a", "b"]).notNull(),
  kind: mysqlEnum("kind", STATES),
  mood: varchar("mood", { length: 5, enum: [Size.A, Size.B] }),
  size: text("size").$type<`${Size}`>(),
});

export const View = () => <p>{"it is no type"}</p>;

// The grammar does not know this.
type Broken = { a: } | ;

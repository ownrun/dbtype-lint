import { bigint, integer, pgTable, smallint, text } from "drizzle-orm/pg-core";

export const orders = pgTable("orders", {
  id: bigint("id", { mode: "number" }).primaryKey(),
  note: text("note").notNull(),
  nickname: text("nickname"),
  color: text("color").notNull(),
  amount: integer("amount").notNull(),
  small: smallint("small").notNull(),
  gone: text("gone"),
  other: ownColumn(),
});

/** The table is not named, so this can be something else. */
export interface Order {
  note: string;
}

@Entity("users")
export class User {
  @Column()
  email: string;

  @Column({ name: "mail" })
  mail: string;

  notStored: string;
}

export const lost = `SELECT id FROM orders WHERE status = 'lost'`;
export const unclear = `SELECT id FROM orders WHERE status = '${lost}'`;

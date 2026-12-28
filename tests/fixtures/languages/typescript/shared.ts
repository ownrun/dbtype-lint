import { z } from "zod";

export enum Color {
  Red = "red",
  Blue = "blue",
}

export const planSchema = z.enum(["free", "pro"]).default("free");
export type Plan = z.infer<typeof planSchema>;

enum Tier {
  One = 1,
  Two,
  Three,
}

const base = ["admin"] as const;
const ROLES = [...base, "member"] as const;

export const userAccounts = pgTable("user_accounts", {
  id: bigint("id", { mode: "number" }).primaryKey(),
  role: text("role_name", { enum: ROLES }).notNull(),
  plan: text().$type<Plan>().notNull(),
  state: stateEnum("state").notNull(),
  theme: varchar("theme", { length: 10, enum: ["dark", "light", "blue"] }),
  tier: integer("tier").$type<Tier>(),
});

const stateEnum = pgEnum("state", ["on", "off"]);

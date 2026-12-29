import { Column, Entity } from "typeorm";
import { MaxLength } from "class-validator";
import { z } from "zod";

const Linked = z.string().max(30);
export type Linked = z.infer<typeof Linked>;

@Entity("plans")
export class Plan {
  @Column() @MaxLength(30) code: string;
  @Column() state: "new" | "in_progress";
  @Column() one: "new" | "in_progress";
  @Column() @MaxLength(30) short: string;
  @Column() @MaxLength(30) slug: string;
  @Column() @MaxLength(30) body: string;
  @Column() @MaxLength(30) fixed: string;
  @Column() @MaxLength(30) tags: string;
  @Column() @MaxLength(30) made: string;
  @Column() @MaxLength(2147483647) huge: string;
  @Column() @MaxLength(30) old: string;
  // dbtype-lint: ignore text-length nobody writes it anymore
  @Column() @MaxLength(30) older: string;
  @Column() linked: Linked;
}

@Entity("twins")
export class Twin {
  @Column() @MaxLength(30) code: string;
}

import { z } from "zod";

const handleSchema = z.string().regex(/^[a-z][a-z0-9_]{2,9}$/);
type Handle = z.infer<typeof handleSchema>;

// It counts an emoji twice, the database counts it once.
type Nick = string & { readonly __brand: "Nick" };
export const parseNick = (value: string): Nick | null =>
  value.length <= 20 ? (value as Nick) : null;

export class Motto {
  private constructor(readonly value: string) {}

  static from(value: string): Motto {
    const count = [...value].length;
    if (count < 1 || count > 50) throw new Error("bad motto");
    return new Motto(value);
  }
}

const ageSchema = z.number().int().min(0).max(150);
type Age = z.infer<typeof ageSchema>;

type AnyPlan = "free" | "pro" | "old";

// The linter does not know this check.
type Zip = string & { readonly __brand: "Zip" };
export function assertZip(value: string): asserts value is Zip {
  if ([...value].length !== 5) throw new Error("length");
  if (value.split(" ").length > 1) throw new Error("spaces");
}

type Phone = string & { readonly __brand: "Phone" };
export function parsePhone(value: string): Phone {
  return normalize(value) as Phone;
}

// The parser does not know the type of `extra`.
interface PersonJson {
  extra?: import("./other.js").Extra[];
  state: Extract<"on" | "off" | "new", "on" | "off">;
}

@Entity("people")
export class Person {
  handle: Handle;
  nick: Nick;
  motto: Motto | null;
  age: Age;
  digest: Uint8Array;
  plan: Exclude<AnyPlan, "old">;
  state: PersonJson["state"];
  zip: Zip;
  phone: Phone;
}

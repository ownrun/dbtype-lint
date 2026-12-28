// Every form of a type with a list of values. The linter must not judge those with Not.
import { z } from "zod";

declare function pgEnum<T extends string>(name: string, all: readonly T[]): { enumValues: T[] };

export type Union = "new" | "paid" | null | undefined;
export type Lead = | "a" | ("b" | "c");
export type Escaped = 'it\'s' | "tab\t" | "a\\b" | "";
export type Plain = `new` | "old";
export type Numbers = 1 | 2 | -3 | 0x10 | 1_000;
export type Chained = Union | Lead | "z";

export enum Text {
  New = "new",
  Paid = "paid",
}
export enum Count {
  Zero,
  One,
  Five = 5,
  Six,
  Minus = -1,
}
export type OneMember = Text.New | Text.Paid;
export type OneNumber = Count.Five;
export type MemberName = keyof typeof Text;

const first = "a" as const;
const NAME = "name";
const TWO = "two" satisfies string;
let changing = "x";
const annotated: string = "x";
export type OfConstant = typeof NAME | typeof first;
export type OfTwo = typeof TWO;
export type NotOfLet = typeof changing;
export type NotOfAnnotated = typeof annotated;

const LIST = ["a", NAME, Text.New, `t`] as const;
const MORE = [...LIST, "more"] as const;
const FROZEN = Object.freeze(["x", "y"] as const);
const loose = ["a", "b"];
export type Element = (typeof LIST)[number];
export type MoreElement = (typeof MORE)[number];
export type FrozenElement = (typeof FROZEN)[number];
export type NotLoose = (typeof loose)[number];

const STATE = { On: "on", "is-off": "off", Named: NAME } as const;
const DEEP = { level: { low: 1 } } as const;
const CODES = { Low: 1, High: 9 } as const;
const looseState = { On: "on" };
export type StateValue = (typeof STATE)[keyof typeof STATE];
export type StateKey = keyof typeof STATE;
export type CodeValue = (typeof CODES)[keyof typeof CODES];
export type NotDeep = (typeof DEEP)[keyof typeof DEEP];
export type NotLooseState = (typeof looseState)[keyof typeof looseState];
export type NotOne = (typeof STATE)["On"];

const KINDS = [
  { id: "a", size: 1 },
  { id: "b", size: 2 },
] as const;
const looseKinds = [{ id: "a" }];
export type KindId = (typeof KINDS)[number]["id"];
export type KindSize = (typeof KINDS)[number]["size"];
export type NotLooseKind = (typeof looseKinds)[number]["id"];

export type Without = Exclude<Element, "a" | "name">;
export type Only = Extract<StateValue | "x", StateValue>;
export type Always = NonNullable<Union>;
export type NotCapital = Uppercase<Union & string>;
export type Template = `${Lead}-x`;
export type Digit = 1 | 2;
export type Product = `a${Lead}/${Digit}`;
export type NotOpen = `${string}-x`;
export type NotMapped = { [K in Lead]: K }[Lead];

interface Order {
  status: "new" | "paid";
  note: string;
  count?: 1 | 2;
}
export type Status = Order["status"];
export type OrderCount = Order["count"];
export type NotField = keyof Order;

const zodEnum = z.enum(["a", "b"]);
const zodDefault = z.enum(LIST).default("a").describe("x");
const zodNative = z.nativeEnum(Text).nullable();
const zodLiteral = z.literal("only");
const drizzle = pgEnum("state", ["on", "off"]);
export type ZodEnum = z.infer<typeof zodEnum>;
export type ZodDefault = z.output<typeof zodDefault>;
export type ZodNative = z.TypeOf<typeof zodNative>;
export type ZodLiteral = z.infer<typeof zodLiteral>;
export type Option = (typeof zodEnum.options)[number];
export type EnumValue = (typeof drizzle.enumValues)[number];

export type Text2 = string;
export type Number2 = number | null;
export type Flag = boolean;
export type Mixed = "a" | string;
export type NotBoth = "a" | 1;
type Generic<T> = T | "a";
export type NotGeneric = Generic<"b">;
export declare namespace Inner {
  export type Hidden = "h" | "i";
}

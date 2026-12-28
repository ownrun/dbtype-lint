// One type for every kind of check that the linter reads. Types whose name starts with Part have a
// check that it cannot read, and must say so. It must not judge those with Not.
import { z } from "zod";

type Brand<T, B> = T & { readonly __brand: B };

const most = 5;
const LETTERS = "abc";

export type Code = string & { readonly __brand: "Code" };
const CODE = /^[A-Z]\d{2,4}$/;
export function parseCode(value: string): Code {
  if (!CODE.test(value)) throw new Error(`bad code ${value}`);
  return value as Code;
}

export type Short = Brand<string, "Short">;
export const toShort = (value: string): Short | null => {
  const text = value.trim().toLowerCase();
  const count = [...text].length;
  if (count === 0 || count > most) {
    return null;
  }
  return text as Short;
};

export class Slug {
  private constructor(readonly value: string) {}
  static parse(value: string): Slug {
    if (/[^a-z0-9-]/.test(value) || !value) {
      throw new Error("bad slug");
    }
    return new Slug(value);
  }
}

export class Label {
  readonly text: string;
  constructor(text: string) {
    if (text.trim().length === 0) throw new Error("blank");
    if ([...text].length > 3) throw new Error("long");
    this.text = text;
  }
}

export type Blank = string & { readonly __brand: "Blank" };
export const isBlank = (value: unknown): value is Blank =>
  typeof value === "string" && value.trim() !== "";

export type Upper = string & { readonly __brand: "Upper" };
export const toUpper = (value: string): Upper => value.toUpperCase() as Upper;

export type Same = string & { readonly __brand: "Same" };
export function isSame(value: string): value is Same {
  return value === value.trim() && Boolean(true) !== undefined;
}
export function assertSame(value: string): asserts value is Same {
  if (value !== value.trim()) throw new Error("spaces");
}
export function parseSame(value: string): Same {
  assertSame(value);
  return value;
}

export type Unit = string & { readonly __brand: "Unit" };
export function parseUnit(value: string): Unit {
  if (value.length > 3 || !/^[a-z_]*$/i.test(value)) throw new Error("bad");
  return value as Unit;
}

export type PartUnit = string & { readonly __brand: "PartUnit" };
export function parsePartUnit(value: string): PartUnit {
  if (value.length < 2 || value.length > 4) throw new Error("bad");
  return value as PartUnit;
}

const KNOWN = ["a", "b", LETTERS] as const;
const HIDDEN = new Set(["b"]);
export type Listed = string & { readonly __brand: "Listed" };
export function parseListed(value: string): Listed | undefined {
  if (!(KNOWN as readonly string[]).includes(value) || HIDDEN.has(value)) return undefined;
  return value as Listed;
}

enum Color {
  Red = "a",
  Blue = "b",
}
export type Enumerated = string & { readonly __brand: "Enumerated" };
export const parseEnumerated = (value: string): Enumerated | null =>
  Object.values(Color).includes(value as Color) ? (value as Enumerated) : null;

export type Switched = string & { readonly __brand: "Switched" };
export function parseSwitched(value: string): Switched {
  switch (value) {
    case "a":
    case LETTERS:
      return value as Switched;
    case "b":
      return "-" as Switched;
    default:
      throw new Error("unknown");
  }
}

export type Pieces = string & { readonly __brand: "Pieces" };
export function parsePieces(value: string): Pieces {
  if (!value.startsWith("a") || value.endsWith("-") || value.includes("bb")) {
    throw new Error("bad");
  } else if (value === "a") {
    throw new Error("short");
  }
  return value as Pieces;
}

export type AnyCase = string & { readonly __brand: "AnyCase" };
const anyCase = new RegExp("^k[a-c]?$", "i");
export function parseAnyCase(value: string): AnyCase {
  if (!anyCase.test(value)) throw new Error("bad");
  return value as AnyCase;
}

export type Emoji = string & { readonly __brand: "Emoji" };
export function parseEmoji(value: string): Emoji {
  if (!/^[^a-z\s]{1,2}$/u.test(value)) throw new Error("bad");
  return value as Emoji;
}

export type PartEmoji = string & { readonly __brand: "PartEmoji" };
export function parsePartEmoji(value: string): PartEmoji {
  if (!/^.{1,2}$/.test(value)) throw new Error("bad");
  return value as PartEmoji;
}

export type PartUnknown = string & { readonly __brand: "PartUnknown" };
export function parsePartUnknown(value: string): PartUnknown {
  if (value === "a") throw new Error("bad");
  if (value.split("b").length > 1) throw new Error("bad");
  return value as PartUnknown;
}

const handleSchema = z.string().trim().toLowerCase().regex(/^[a-z][a-z0-9-]*$/, "bad").max(4);
export type Handle = z.infer<typeof handleSchema>;

const titleSchema = z
  .string()
  .min(1, { message: "empty" })
  .refine((value) => value !== "b")
  .brand<"Title">();
export type Title = z.infer<typeof titleSchema>;

const prefixedSchema = z.string().startsWith("a").endsWith("c").includes("b").nullable();
export type Prefixed = z.infer<typeof prefixedSchema>;

const partMailSchema = z.string().min(3).email();
export type PartMail = z.infer<typeof partMailSchema>;

export type Level = number & { readonly __brand: "Level" };
export function parseLevel(value: number): Level {
  if (!Number.isInteger(value) || value < 0 || 100 < value || value === 7) throw new Error("bad");
  return value as Level;
}

export type PartAmount = number & { readonly __brand: "PartAmount" };
export function parsePartAmount(value: number): PartAmount {
  if (value <= 0) throw new Error("bad");
  return value as PartAmount;
}

const countSchema = z.number().int().positive().lt(100).max(50);
export type Count = z.infer<typeof countSchema>;

export type NotCleanedLater = string & { readonly __brand: "NotCleanedLater" };
export function parseNotCleanedLater(value: string): NotCleanedLater {
  if ([...value].length < 3) throw new Error("short");
  return value.trim() as NotCleanedLater;
}

export type NotTried = string & { readonly __brand: "NotTried" };
export function parseNotTried(value: string): NotTried {
  try {
    if (value === "a") throw new Error("bad");
  } catch {
    return "b" as NotTried;
  }
  return value as NotTried;
}

export type NotReplaced = string & { readonly __brand: "NotReplaced" };
export function parseNotReplaced(value: string): NotReplaced {
  value = value.replace("a", "b");
  return value as NotReplaced;
}

export type NotFallen = string & { readonly __brand: "NotFallen" };
export function parseNotFallen(value: string): NotFallen {
  let found = "";
  switch (value) {
    case "a":
      found = "x";
    case "b":
      throw new Error(found);
  }
  return value as NotFallen;
}

const notPipedSchema = z.string().transform((value) => value + "a");
export type NotPiped = z.infer<typeof notPipedSchema>;

const notLateSchema = z.string().min(3).trim();
export type NotLate = z.infer<typeof notLateSchema>;

// The check is about a clean copy, and the text is stored as it came.
export type PartCopy = string & { readonly __brand: "PartCopy" };
function isClean(value: string): boolean {
  const text = value.trim();
  return text !== "" && text !== "a";
}
export function parsePartCopy(value: string): PartCopy {
  if (!isClean(value)) throw new Error("bad");
  return value as PartCopy;
}

export type PartGlobal = string & { readonly __brand: "PartGlobal" };
const GLOBAL = /^a+$/g;
export function parsePartGlobal(value: string): PartGlobal {
  GLOBAL.lastIndex = 0;
  if (value !== "b" && GLOBAL.test(value)) throw new Error("bad");
  return value as PartGlobal;
}

export type PartLoop = string & { readonly __brand: "PartLoop" };
export function parsePartLoop(value: string): PartLoop | null {
  for (const letter of value) {
    if (letter === "b") return null;
    if (letter === "z") throw new Error("bad");
  }
  return value as PartLoop;
}

export type Direct = string & { readonly __brand: "Direct" };
export const isDirect = function (value: any): value is Direct {
  if (value == null || typeof value !== "string") return false;
  if (value === "a") return false;
  return value.length === 0 ? false : true;
};

export type Assured = string & { readonly __brand: "Assured" };
export function assertAssured(value: string): asserts value is Assured {
  if (value.trim()) return;
  throw new Error("blank");
}

export type PartReparsed = string & { readonly __brand: "PartReparsed" };
const wordSchema = z.string().length(3).nonempty();
export function parsePartReparsed(value: unknown): PartReparsed {
  const parsed = wordSchema.parse(value);
  return <PartReparsed>(<unknown>parsed);
}

export type Safe = string & { readonly __brand: "Safe" };
const smallSchema = z.string().regex(new RegExp("^[^\\s-]\\w?$", "u"));
export function parseSafe(value: string): Safe | null {
  const isWide = value.trim().length >= 1;
  console.log("checked");
  if (isWide && smallSchema.safeParse(value).success) return value as Safe;
  return null;
}

export class Name {
  readonly name: string;
  constructor(name: string) {
    this.name = name.trim();
  }
}
export class Made {
  private constructor(public readonly value: string) {
    if (value.length < 1) throw new Error("empty");
  }
  static of(value: string): Made {
    return new this(value.toLowerCase());
  }
}

export type Escapes = string & { readonly __brand: "Escapes" };
export function parseEscapes(value: string): Escapes {
  if (!/^(?:[[&~]|\u0041\d*|\/?\x61|\t|(b|c)+)$/s.test(value) && !/^[a-z]\.?$/.test(value)) {
    throw new Error("bad");
  }
  return value as Escapes;
}

export type Below = number & { readonly __brand: "Below" };
export function parseBelow(value: number): Below {
  if (typeof value !== "number" || Number.isNaN(value) || !Number.isFinite(value)) throw new Error();
  if (!Number.isSafeInteger(value) || !value) throw new Error("bad");
  return value as Below;
}
const minusSchema = z.number().int().negative().gte(-128).finite();
export type Minus = z.infer<typeof minusSchema>;
const zeroSchema = z.number().int().nonnegative().gt(1).lte(100).safe();
export type Zero = z.infer<typeof zeroSchema>;
const underSchema = z.number().int().nonpositive();
export type Under = z.infer<typeof underSchema>;

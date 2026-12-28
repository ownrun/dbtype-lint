// Fields of `z.object`. `run.sh` asks zod which values pass.
// `part...`: the linter cannot read a check, so it may only accept more.
import { z } from "zod";

const STATES = ["a", "ab"] as const;
const wordSchema = z.enum(["b", "c"]);
const slugSchema = z.string().min(1).max(3);

export const rowSchema = z
  .object({
    listed: z.enum(["a", "b"]),
    constant: z.enum(STATES),
    word: wordSchema,
    maybe: wordSchema.nullable().optional(),
    partSlug: slugSchema,
    only: z.literal("abc"),
    pattern: z.string().regex(/^[a-z]+$/).nullable(),
    amount: z.number().int().min(1).max(100),
    partEmail: z.string().email(),
    partHalf: z.number().min(5),
  })
  .strict();

export type Row = z.infer<typeof rowSchema>;

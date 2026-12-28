import { z } from "zod";

const kindSchema = z.enum(["a", "b", "c"]);

const zodOrderSchema = z.object({
  state: z.enum(["new", "done"]).default("new"),
  kind: kindSchema.nullable(),
  size: z.string(),
  note: z.string().max(20),
});

export type ZodOrder = z.infer<typeof zodOrderSchema>;

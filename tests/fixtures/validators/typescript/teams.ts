import { z } from "zod";

// Without a type, the name of the constant says which table it is for.
export const planSchema = z.object({ code: z.string().max(20) });

// The type of the table says more than the schema of a form.
export const userSchema = z.object({ code: z.string().max(99) });

// This one has another name.
export const teamSchema = z.object({ code: z.string().max(99) });
export type TeamForm = z.infer<typeof teamSchema>;

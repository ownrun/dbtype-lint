import { z } from "zod";

export const ROLES = ["owner", "editor", "viewer"] as const;
export type Role = (typeof ROLES)[number];

export const inviteCode = z.string().regex(/^[A-Z0-9]{8}$/);
export type InviteCode = z.infer<typeof inviteCode>;

export interface InviteRow {
  id: string;
  role: Role;
  state: "sent" | "accepted" | "expired";
  code: InviteCode;
}

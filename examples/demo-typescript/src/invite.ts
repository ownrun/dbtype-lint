export const ROLES = ["owner", "editor", "viewer"] as const;
export type Role = (typeof ROLES)[number];

export interface InviteRow {
  id: string;
  role: Role;
  state: "sent" | "accepted" | "expired";
}

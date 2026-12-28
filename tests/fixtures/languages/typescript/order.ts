import { Color } from "./shared";

export type OrderStatus = "new" | "paid";

export const SIZES = ["small", "large"] as const;
export type Size = (typeof SIZES)[number];

export const Level = { Low: 0, Middle: 1, High: 2 } as const;
export type Level = (typeof Level)[keyof typeof Level];

export type Note = string;

const loose = ["web", "app"];
export type Source = (typeof loose)[number];

export interface OrderRow {
  id: string;
  status: OrderStatus;
  size: Size | null;
  color: Color;
  level?: Level;
  note: Note;
  label: "abc" | "long";
  flags: number;
  source: Source;
  readonly kind: "a" | "b" | undefined;
}

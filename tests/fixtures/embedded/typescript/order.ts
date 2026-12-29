import { Meta } from './meta'

export interface Order extends Audit, Meta, Customer, Left, Right, Omit<Hidden, 'id'> {
  id: number
  mode: Mode
}

export class Invoice extends Audited {
  id: number
}

export abstract class Audited {
  status: Status
}

export interface Audit extends Deep {
  created_by: string
  mode: Status
}

interface Deep {
  status: Status
}

export interface Customer {
  kind: Kind
}

interface Left {
  level: Level
}

interface Right {
  level: Level
}

interface Hidden {
  authorRole: Role
}

export type Status = 'new' | 'paid'
export type Kind = 'big' | 'small'
export type Level = 'low' | 'high'
export type Mode = 'slow' | 'fast'
export type Role = 'admin' | 'member'

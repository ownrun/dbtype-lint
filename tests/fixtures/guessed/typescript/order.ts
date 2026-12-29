export interface Order {
  id: number
  status: string
  size: string
}

export type OrderStatus = 'new' | 'paid'
export type OrderSize = 's' | 'm' | 'l'

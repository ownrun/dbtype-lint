import { Base } from 'library'
import { Wrong } from './wrong'

export interface Parcel extends Buyer, Base, Profile {
  id: number
}

// From a `JOIN`: `parcels` has no email.
interface Buyer extends Below {
  joined: Wrong
  email: string
}

// Also from that `JOIN`.
interface Below {
  below: Wrong
}

// For `user_profiles`.
interface Profile {
  profile: Wrong
}

// The constructor can say more about `covered`.
export class ParcelEntity extends Covered {
  public constructor(readonly covered: 'a' | 'b') {
    super()
  }
}

abstract class Covered {
  abstract covered: Wrong
}

// The own field of `Order` says more about `orders.mode`.
export interface OrderRow extends Extra {
  id: number
}

interface Extra {
  mode: Wrong
}

export interface Item {
  id: number
  state: ItemState
}

export interface OrderItem extends Item {
  quantity: number
}

export type ItemState = 'active' | 'retired'

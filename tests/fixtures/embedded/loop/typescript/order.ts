abstract class Audited {
  @Column()
  editor: string
}

@Entity('orders')
export class Order extends Audited {
  @Column()
  note: string
}

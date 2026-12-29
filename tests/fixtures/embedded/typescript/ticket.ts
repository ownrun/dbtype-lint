import { Wrong } from './wrong'
import { Kind, Status } from './order'

@Entity('tickets')
export class Ticket extends Tracked {
  @PrimaryColumn()
  id: number

  constructor(@Inject() private readonly dropped: string) {
    super()
  }

  get label(): string {
    return this.dropped
  }
}

// The missing column is reported only once.
@Entity('tickets')
export class TicketNote extends Ticket {}

abstract class Tracked extends Nested {
  @Column()
  status: Status

  @Column({ name: 'gone' })
  gone: string
}

abstract class Nested extends Owned {
  @Column()
  dropped: Wrong

  @Column()
  size: Kind
}

// Nobody reads the constant, so the name of the column is unclear.
abstract class Owned {
  @Column({ name: OWNER })
  holder: string
}

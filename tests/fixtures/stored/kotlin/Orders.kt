package store

import jakarta.persistence.*

@Entity
@Table(name = "orders")
class Order(
    @Id val id: Long?,
    val note: String,
    @Column(name = "amount") val amount: Int,
    @Column(name = "shipped_at") val shippedAt: Long,
    @Column(name = "nickname") val nickname: Long?,
)

object Parcels : Table("parcels") {
    val id = long("id")
    val note = text("note")
    val weight = integer("weight")
    val size = long("size")
    val gone = varchar("gone", 3).nullable()
    val other = lookup("not_a_column")
}

val lost = """
    SELECT id
    FROM orders
    WHERE status = 'lost'"""
val sent = "UPDATE orders SET status = 'sent'"
val unclear = "UPDATE orders SET status = 'sent$suffix'"

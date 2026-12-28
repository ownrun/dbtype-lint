package store

import jakarta.persistence.*

@MappedSuperclass
abstract class Base(
    @Id open val id: Long?,
    open val amount: Int,
)

@Entity
@Table(name = "boxes")
class Box(id: Long?, amount: Int, val twice: Int, val half: Int) : Base(id, amount)

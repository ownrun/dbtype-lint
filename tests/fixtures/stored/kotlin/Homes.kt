package store

import jakarta.persistence.*

@Embeddable
data class Place(val size: Int, val height: Int?)

@Entity
@Table(name = "homes")
class Home(
    @Id val id: Long,
    @Embedded
    @AttributeOverride(name = "size", column = Column(name = "home_size"))
    val home: Place,
    @Embedded
    @AttributeOverrides(AttributeOverride(name = "size", column = Column(name = "work_size")))
    val work: Place,
    @get:Column(name = "room_count")
    val rooms: Int,
)

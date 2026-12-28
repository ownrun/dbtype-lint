package shop

import org.jetbrains.exposed.dao.id.LongIdTable
import org.jetbrains.exposed.sql.Table

const val KIND = "kind"

object Orders : LongIdTable("orders") {
    val status = customEnumeration("status", "order_status", { OrderStatus.valueOf(it as String) }, { it.name })
    val size = enumerationByName<Size>("size", 10).nullable()
    val color = enumerationByName("color", 10, Color::class).default(Color.red)
    val level = enumeration("level", Level::class)
    val note = varchar("note", 5)
    val flags = integer("flags")
    val kind = enumerationByName<Kinds.Kind>(KIND, 1).index()
    val unit = text("unit").transform({ it }, { it })
    private val cache = buildCache("cache")
}

enum class OrderStatus(val text: String, val rank: Int = 0) {
    @SerialName("new")
    NEW("NEU"),

    @SerialName("paid")
    PAID("BEZAHLT", rank = 1),

    @SerialName("sent")
    SENT(rank = 2, text = "GESENDET"),
}

enum class Size { small, large }

enum class Color { red, blue, green }

enum class Level {
    LOW,
    HIGH;

    fun isLow() = this == LOW
}

class Kinds {
    enum class Kind { a, b }
}

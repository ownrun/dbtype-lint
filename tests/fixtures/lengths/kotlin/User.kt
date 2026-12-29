@Entity
@Table(name = "users")
class User(
    @Id val id: Long,
    @field:Size(max = 30) val code: String,
    @field:Size(max = 20) val name: String,
    @field:Pattern(regexp = "^[a-z]{1,40}$") val slug: String,
    @Enumerated(EnumType.STRING) val status: Status,
    @field:NotEmpty val title: String,
    @field:Email @field:Size(max = 50) val email: String,
    val nick: String,
    @field:Size(max = 500) val note: String,
)

enum class Status { NEW, IN_PROGRESS }

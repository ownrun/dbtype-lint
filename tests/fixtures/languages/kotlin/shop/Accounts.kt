package shop

import jakarta.persistence.*
import jakarta.validation.constraints.Size

@Entity
@Table(name = "user_accounts")
data class UserAccount(
    @Id val id: Long? = null,
    @field:Enumerated(EnumType.STRING) val roleName: Role,
    // Without `field:`, only the constructor would check it, and it does not.
    @Size(max = 3) val plan: String,
    @Type(PostgreSQLEnumType::class) val state: State = State.ON,
    @Enumerated(EnumType.STRING) val theme: Theme?,
) {
    enum class Role { admin, member }

    val tier: Tier = Tier.FREE
    val isPaid get() = tier != Tier.FREE
    val name by lazy { "x" }
}

enum class State { ON, OFF }

enum class Theme { dark, light, }

enum class Tier { FREE, PRO }

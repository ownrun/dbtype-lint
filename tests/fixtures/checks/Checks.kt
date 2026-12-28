// The same as `Checks.java` in Kotlin, with names that end with `K`.

const val MOST = 100
val LETTERS = Regex("""\w+""")

@JvmInline
value class PartShortK(val value: String) {
    init {
        require(value.length in 1..3) { "$value is too long" }
    }
}

data class InkedK(val value: String) {
    init {
        require(!value.isBlank())
    }

    companion object {
        fun of(value: String) = InkedK(value.trim())
    }
}

class SlugK(val value: String) {
    init {
        require(SLUG.matches(value)) { "no slug" }
        check(value != "abc")
    }

    companion object {
        private val SLUG = Regex("^[a-z][a-z0-9-]*$")
    }
}

class CodeK(val value: String) {
    init {
        if (!value.matches("""[A-Z]\d+""".toRegex())) {
            throw IllegalArgumentException()
        } else if (value.endsWith("2") || value == "A1234") {
            throw IllegalArgumentException()
        }
    }
}

class WordK(val value: String) {
    init {
        require(value matches LETTERS && value.contains("b"))
    }

    init {
        // Another block
        require(this.value.isNotEmpty())
    }
}

class SolidK(val value: String) {
    init {
        if (!LETTERS.matches(value) || value.startsWith("a")) throw IllegalArgumentException()
    }
}

class PercentK(val value: Int) {
    init {
        require(value in 0..MOST)
        require(value !in 2..<7) { "not these" }
    }
}

class LevelK(val value: Int) {
    init {
        require(value == 1 || value in 6 until 50 || 99 <= value)
    }
}

class PartStepK(val value: String) {
    init {
        requireNotNull(value)
        require(value.isNotBlank())
        require(value.all { it.isLetter() })
    }
}

class PartOtherK(val value: String) {
    init {
        require(value.isNotEmpty())
        val first = value.first()
        require(first != 'a')
    }
}

class NotCleanedK(val value: String) {
    init {
        val value = value.trim()
        require(value.isNotEmpty())
    }
}

class NotPublicK private constructor(val value: String) {
    init {
        require(value.isNotEmpty())
    }
}

class NotFixedK(var value: String) {
    init {
        require(value.isNotEmpty())
    }
}

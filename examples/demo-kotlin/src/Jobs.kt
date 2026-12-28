package jobs

import org.jetbrains.exposed.dao.id.LongIdTable

/** The linter sees that the database has these texts, and not the names. */
enum class JobStatus(val value: String) {
    QUEUED("queued"),
    RUNNING("running"),
    DONE("done"),
    FAILED("failed"),
}

enum class Source { API, CRON, WEBHOOK }

object Jobs : LongIdTable("jobs") {
    val source = enumerationByName<Source>("source", 10)
}

const val FINISHED = "SELECT id FROM jobs WHERE status = 'finished'"

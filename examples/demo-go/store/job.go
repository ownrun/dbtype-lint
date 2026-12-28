package store

type JobStatus string

const (
	JobStatusQueued  JobStatus = "queued"
	JobStatusRunning JobStatus = "running"
	JobStatusDone    JobStatus = "done"
	JobStatusFailed  JobStatus = "failed"
)

type Priority int

const (
	Low Priority = iota
	Normal
	High
	Urgent
)

type Source string

const (
	API  Source = "api"
	Cron Source = "cron"
	Hook Source = "webhook"
)

type Job struct {
	ID       int64     `db:"id"`
	Status   JobStatus `db:"status"`
	Priority Priority  `db:"priority"`
	Source   *Source   `db:"source"`
}

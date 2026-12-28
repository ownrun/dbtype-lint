package store

import (
	"errors"
	"regexp"
)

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

var slugPattern = regexp.MustCompile(`^[a-z][a-z0-9-]*$`)

type Slug string

func NewSlug(s string) (Slug, error) {
	if len(s) < 3 || len(s) > 30 || !slugPattern.MatchString(s) {
		return "", errors.New("bad slug")
	}
	return Slug(s), nil
}

type Job struct {
	ID       int64     `db:"id"`
	Status   JobStatus `db:"status"`
	Priority Priority  `db:"priority"`
	Source   *Source   `db:"source"`
	Slug     Slug      `db:"slug"`
}

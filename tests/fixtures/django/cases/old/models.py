from django.db import models


class Result(models.Model):
    """Another database has a table of the same name."""

    old_value = models.IntegerField()

    class Meta:
        db_table = "result"

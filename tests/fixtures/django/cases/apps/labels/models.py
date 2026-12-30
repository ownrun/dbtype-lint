from django.db import models


class Label(models.Model):
    """The folder `apps` is no `apps.py`."""

    text = models.CharField(max_length=30)

import functools

from django.contrib.auth.models import Group
from django.contrib.sessions.base_session import AbstractBaseSession
from django.db import connection, models

try:
    from other.models import KeyBase
except ImportError:
    KeyBase = models.Model

STATES = [("new", "New")]
STATES.append(("paid", "Paid"))
KINDS = [("file", "Of the file")]
KeyField = functools.partial(models.UUIDField, primary_key=True)


class State(models.TextChoices):
    NEW = "new", "New"
    PAID = "paid", "Paid"


class Stamped(models.Model):
    created = models.DateTimeField()

    class Meta:
        abstract = True


class Team(Stamped, Group):
    """Its key is `group_ptr_id`."""


class Session(AbstractBaseSession):
    account = models.IntegerField()


class Made(models.Model):
    key = KeyField()
    text = models.TextField()


class Keyed(KeyBase, Stamped):
    text = models.TextField()


class Wide(models.Model):
    text = models.CharField(max_length=10)


class Wide(models.Model):
    other = models.CharField(max_length=10)


class First(models.Model):
    size = models.CharField(max_length=10)

    class Meta:
        abstract = True


class Second(First):
    size = models.IntegerField()

    class Meta:
        abstract = True


class Third(First):
    class Meta:
        abstract = True


class Forked(Third, Second):
    """Django takes the text of `First`."""


class Order(Stamped):
    KINDS = {"web": "Web", "phone": "Phone"}

    changed = models.CharField(max_length=9, choices=STATES)
    kind = models.CharField(max_length=9, choices=KINDS)
    both = models.CharField(max_length=9, choices=State.choices, null=True, blank=True)
    usual = models.CharField(max_length=9, choices=State.choices, default="none")
    number = models.CharField(max_length=9, choices=((1, "One"), (2, "Two")))
    above = models.IntegerField(choices=((1, "One"), (2, "Two")))
    named = models.CharField("Label", "column", max_length=9)
    renamed = models.CharField(name="new_name", max_length=9)
    if connection.vendor != "oracle":
        created = None


class CustomerData(models.Model):
    note = models.TextField()

    class Meta:
        db_table = "customer_data"


class Result(models.Model):
    value = models.IntegerField()

    class Meta:
        db_table = "result"

from django.contrib.postgres.fields import ArrayField
from django.db import models
from django.utils.translation import gettext_lazy as _

SMALL = "small"
SIZES = [(SMALL, _("Small")), ("Others", [("large", "Large"), ("huge", "Huge")])]


class State(models.TextChoices):
    NEW = "new", _("New")
    PAID = "paid"

    __empty__ = "(none)"


class Level(models.IntegerChoices):
    LOW = 1, "low"
    HIGH = 2


class Stamped(models.Model):
    created = models.DateTimeField(auto_now_add=True)
    note = models.CharField(max_length=10)

    class Meta:
        abstract = True
        ordering = ["created"]


class Mixin:
    """This is no model, so Django does not see its field."""

    lost = models.CharField(max_length=3)


class Customer(models.Model):
    code = models.CharField(max_length=7, primary_key=True)
    friends = models.ManyToManyField("self")


class Order(Mixin, Stamped):
    COLORS = (("red", "Red"), ("blue", "Blue"))
    KINDS = ["web", "phone"]

    state = models.CharField(max_length=9, choices=State.choices, default=State.NEW)
    size = models.CharField(max_length=5, choices=SIZES, null=True)
    color = models.CharField(max_length=4, choices=COLORS, blank=True)
    kind = models.CharField(max_length=5, choices=[(kind, kind) for kind in KINDS])
    level = models.SmallIntegerField(choices=Level.choices)
    amount = models.PositiveIntegerField(choices=Level.choices)
    owner = models.ForeignKey(Customer, on_delete=models.CASCADE)
    seller = models.ForeignKey(Customer, models.CASCADE, null=True, db_column="sold_by", related_name="+")
    email = models.EmailField()
    is_open = models.BooleanField()
    data = models.BinaryField()
    tags = ArrayField(models.CharField(max_length=4))
    double = models.GeneratedField(
        expression=models.F("amount") * 2, output_field=models.IntegerField(), db_persist=True
    )


class Gift(Order):
    """It has the key of its order, and the other fields are in the table of that one."""

    text = models.TextField()


class OpenOrder(Order):
    class Meta:
        proxy = True


class Short(Stamped):
    note = None

    class Meta(Stamped.Meta):
        db_table = 'archive"."shorts'

from django.db import models

NEW = "new"
PAID = "paid"
STATES = [(NEW, "New"), (PAID, "Paid")]
LABELS = {}
LABELS[NEW] = "A new one"


class State(models.TextChoices):
    OPEN = "open"
    SHUT = "shut"


class SaleState(models.TextChoices):
    NEW = "new"
    PAID = "paid"


class Leveled(models.Model):
    class Level(models.IntegerChoices):
        LOW = 1
        HIGH = 2

    class Meta:
        abstract = True


class Sale(Leveled):
    NEW = "n"
    ONE, TWO = 1, 2

    listed = models.CharField(max_length=9, choices=STATES)
    alias = models.CharField(max_length=9)
    gone = models.IntegerField()


class Lead(models.Model):
    State = SaleState

    state = models.CharField(max_length=9, choices=State.choices)
    level = models.IntegerField(choices=Sale.Level.choices)


class SaleName(models.Model):
    """It only reads some columns, so it does not say that `Sale` is for another database."""

    alias = models.CharField(max_length=9)

    class Meta:
        db_table = "sales_sale"
        managed = False

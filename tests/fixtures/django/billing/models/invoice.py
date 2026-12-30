from django.db import models as db

from shop.models import SIZES, State


class Invoice(db.Model):
    """No apps.py names the app, so its folder does."""

    state = db.CharField(max_length=9, choices=State)
    size = db.CharField(max_length=5, choices=SIZES)

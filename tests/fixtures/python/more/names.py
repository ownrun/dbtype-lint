# -*- coding: latin-1 -*-
"""Kein Problem für den Linter."""
from enum import Enum
from typing import Literal

# Only for an API.
State = Literal["ok", "error"]


class Named(str, Enum):
    WRONG = "wrong"


class Names:
    USER = "user_id"

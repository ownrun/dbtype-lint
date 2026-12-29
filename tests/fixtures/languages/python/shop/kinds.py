"""Types that several tables have."""

import enum
from typing import Literal

Color = Literal["red", "blue", "green"]


class OrderStatus(str, enum.Enum):
    NEW = "new"
    PAID = "paid"
    SENT = "sent"
    # The second name of a value is no member of its own.
    OPEN = "new"

    @property
    def is_open(self) -> bool:
        return self is OrderStatus.NEW


class Size(enum.Enum):
    small = 1
    large = 2


class Level(enum.IntEnum):
    LOW = 0
    HIGH = 1


class Role(enum.StrEnum):
    ADMIN = enum.auto()
    MEMBER = enum.auto()


class State(enum.Enum):
    ON = "on"
    OFF = "off"

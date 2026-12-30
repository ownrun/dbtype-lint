import enum
from datetime import datetime
from typing import Annotated, ClassVar, Optional

from sqlmodel import Field, SQLModel, String

Code = Annotated[str, Field(max_length=8)]


class State(str, enum.Enum):
    NEW = "new"
    PAID = "paid"


class Kind(enum.Enum):
    WEB = "web"
    PHONE = "phone"


class Stamped(SQLModel):
    kinds: ClassVar[list[str]] = []
    created: datetime = Field(default_factory=datetime.now)
    note: Optional[str] = Field(default=None, max_length=20)


class Coded:
    """A mixin, and no model."""

    code: Code


WRITTEN = Field(sa_type=String(9))


class Named(SQLModel):
    title: str


class Titled(SQLModel):
    title: Optional[str] = None

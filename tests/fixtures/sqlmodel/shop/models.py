from typing import Any, Final, List, Literal, Optional

import sqlalchemy as sa
from sqlmodel import Column, Enum, Field, Relationship, SQLModel, String

from .base import WRITTEN, Code, Coded, Kind, Named, Stamped, State, Titled

STATE = Enum(State, name="written_state", values_callable=lambda all: [one.value for one in all])


class TeamBase(SQLModel):
    name: str = Field(index=True, max_length=30)
    label: str


class Team(TeamBase, table=True):
    id: Optional[int] = Field(default=None, primary_key=True)
    # This counts, and not the one of the base.
    label: str | None = None
    orders: List["ShopOrder"] = Relationship(back_populates="team")


class TeamCreate(TeamBase):
    """No table, as nearly every project has some of them."""

    secret: str


class ShopOrder(Stamped, Coded, table=True):
    id: int | None = Field(default=None, primary_key=True)
    # By name, such as `NEW`.
    state: State = State.NEW
    # By value.
    written: State = Field(sa_column=Column(STATE, nullable=False))
    kind: Kind = Field(sa_type=Enum(Kind, native_enum=False, create_constraint=True, name="kind"))
    source: Literal["web", "mail"] = Field(sa_type=String(4))
    # Only the `Column` counts, so this one can be NULL.
    free: str = Field(max_length=3, sa_column=Column(sa.String(5)))
    renamed: str = Field(sa_column_kwargs={"name": "new_name"}, max_length=9)
    other: Code | None = None
    asked: str | None = Field(nullable=False)
    team_id: int | None = Field(default=None, foreign_key="team.id")
    team: Optional[Team] = Relationship(back_populates="orders")


class Child(TeamBase, table=True):
    __tablename__ = "kids"
    __table_args__ = {"schema": "app"}

    id: int = Field(primary_key=True)
    name: str = Field(max_length=5)


class ChildRead(Child):
    """Its base has a table, so it has none."""

    size: int


class Seen(Named):
    pass


class Label(Seen, Titled, table=True):
    """The first base wins, also with what it has from its own base."""

    MOST: Final[int] = 5
    model_config: dict[str, Any] = {"extra": "ignore"}

    id: int = Field(primary_key=True)
    score: float = 0.5
    # A `Field` of another file can say how the enum is written.
    state: State = WRITTEN

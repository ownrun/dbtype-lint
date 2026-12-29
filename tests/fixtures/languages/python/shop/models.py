from __future__ import annotations

from typing import Literal, Optional

import sqlalchemy as sa
from sqlalchemy.orm import DeclarativeBase, Mapped, mapped_column

from . import kinds
from .kinds import Color, OrderStatus, Role
from .kinds import State as Switch


class Base(DeclarativeBase):
    pass


class Order(Base):
    __tablename__ = "orders"

    id: Mapped[int] = mapped_column(primary_key=True)
    status: Mapped[OrderStatus] = mapped_column(
        sa.Enum(OrderStatus, name="order_status", values_callable=lambda all: [one.value for one in all])
    )
    # Without `values_callable`, the names go to the database.
    size: Mapped[kinds.Size]
    color: Mapped[Color] = mapped_column(sa.String(10))
    level: Mapped[kinds.Level] = mapped_column(sa.SmallInteger)
    note: Mapped[str] = mapped_column(sa.String(5))
    flags: Mapped[int]
    source = sa.Column(sa.Enum("web", "app", name="source"), nullable=False)
    kind: Mapped["Literal['a', 'b']"]


class UserAccount(Base):
    __tablename__ = "user_accounts"

    id: Mapped[int] = mapped_column(primary_key=True)
    role: Mapped[Role] = mapped_column("role_name", sa.String)
    plan: Mapped[Role] = mapped_column(sa.String)
    # Names where the database has values.
    state: Mapped[Switch]
    theme: Mapped[Optional[Literal["dark", "light"]]]

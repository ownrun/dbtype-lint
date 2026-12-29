import enum
from typing import Literal

from sqlalchemy import Enum, String, text
from sqlalchemy.orm import DeclarativeBase, Mapped, mapped_column


class TicketState(enum.Enum):
    OPEN = "open"
    CLOSED = "closed"


class Priority(str, enum.Enum):
    LOW = "low"
    HIGH = "high"


class Base(DeclarativeBase):
    pass


class Ticket(Base):
    __tablename__ = "tickets"

    id: Mapped[int] = mapped_column(primary_key=True)
    state: Mapped[TicketState] = mapped_column(
        Enum(TicketState, name="ticket_state", values_callable=lambda all: [one.value for one in all])
    )
    # SQLAlchemy stores the names here: `LOW`, and not `low`.
    priority: Mapped[Priority]
    source: Mapped[Literal["web", "mail", "phone"]] = mapped_column(String)
    owner: Mapped[str]


OLD = text("SELECT id FROM tickets WHERE state = 'done'")

from sqlalchemy import BigInteger, Column
from sqlalchemy.orm import DeclarativeBase, Mapped, declared_attr, mapped_column

from app.kinds import Mood
from app.types import SharedMood


class Base(DeclarativeBase):
    pass


class Created(Base):
    __abstract__ = True

    created_at = Column(BigInteger, nullable=False)


class Feels:
    @declared_attr
    def mixed(cls) -> Mapped[Mood]:
        """Each table gets a column of its own."""
        return mapped_column(SharedMood)

    hidden: Mapped[int]


class NamedAfterClass:
    @declared_attr.directive
    def __tablename__(cls) -> str:
        return cls.__name__.lower()

    id: Mapped[int] = mapped_column(primary_key=True)

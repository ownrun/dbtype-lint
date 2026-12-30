import enum

import sqlalchemy as sa
from sqlalchemy import Column, Enum, TypeDecorator
from sqlalchemy import String as Str
from sqlalchemy.dialects.mysql import VARCHAR
from sqlalchemy.orm import Mapped, mapped_column

from .limits import DOUBTFUL, LONGEST

SHORT = 500


class Status(enum.Enum):
    NEW = 1
    IN_PROGRESS = 2


class Hashed(TypeDecorator):
    impl = Str(500)


class User(Base):
    __tablename__ = "users"
    SHORT = 20

    id = Column(sa.BigInteger, primary_key=True)
    code: Mapped[str] = mapped_column(Str(30))
    # The number of the class.
    name = Column(sa.String(SHORT), nullable=False)
    slug = Column(VARCHAR(length=LONGEST), nullable=False)
    # SQLAlchemy stores the names.
    status = Column(Enum(Status, native_enum=False), nullable=False)
    # Nobody knows what these write.
    title = Column(Hashed(500), nullable=False)
    email = Column(sa.String(50).with_variant(sa.String(20), "postgresql"), nullable=False)
    nick = Column(sa.String(DOUBTFUL), nullable=False)
    note = Column(sa.String(500), nullable=False)
    # The last one counts.
    name = Column(sa.String(900), nullable=False)
    name = Column(sa.String(SHORT), nullable=False)


class Archived(Base):
    """This is not the table in the SQL."""

    __tablename__ = "users"
    __table_args__ = {"schema": "archive"}

    code = Column(sa.String(900), nullable=False)
    gone = Column(sa.String(900), nullable=False)

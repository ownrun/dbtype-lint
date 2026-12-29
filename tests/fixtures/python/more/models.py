import enum
from enum import Enum as PyEnum
from typing import Literal, Optional

from sqlalchemy import ARRAY, Column, ForeignKey, Integer, String, Table
from sqlalchemy import Enum as SAEnum
from sqlalchemy.orm import DeclarativeBase, Mapped, mapped_column
from sqlalchemy.sql import quoted_name
from strenum import StrEnum

from more.names import Names

SCHEMA = "app"


def values_of(members):
    return [one.value for one in members]


class Base(DeclarativeBase):
    # It says nothing about enums.
    type_annotation_map = {str: String(50)}


class Size(PyEnum):
    SMALL = "small"
    LARGE = "large"
    # The second name of a member.
    DEFAULT = SMALL


class Span(str, PyEnum):
    _1m = "1m"
    DAY = "day"


class Auto(StrEnum):
    # This package takes the name as it is.
    S = enum.auto()
    L = enum.auto()


class Named(str, PyEnum):
    def _generate_next_value_(name, start, count, last_values):
        return name

    NEW = enum.auto()
    OLD = enum.auto()


class Status(PyEnum):
    UP = 1
    DOWN = 2


class Rank(enum.IntEnum):
    LOW = 1
    HIGH = 2


class Day(PyEnum):
    MON = 1
    TUE = 2


Mode = PyEnum("Mode", "ON OFF")
CODES = ("a", "b")


class Order(Base):
    __tablename__ = "orders"
    __table_args__ = ({"schema": SCHEMA},)

    class Status(PyEnum):
        DRAFT = 1
        SENT = 2

    CODES = ("x", "y")

    id: Mapped[int] = mapped_column(primary_key=True)
    size: Mapped[Size]
    # Not the type `state` of the database.
    state: Mapped[Literal["new", "paid"]]
    nested: Mapped[Status]
    code = Column(SAEnum(*CODES, native_enum=False), nullable=False)
    auto: Mapped[Auto] = mapped_column(String)
    # Nobody can read its values, and `Named` in another file is not meant.
    other: Mapped[Named] = mapped_column(String)
    helped: Mapped[Size] = mapped_column(SAEnum(Size, name="helped", values_callable=values_of))
    made = Column(SAEnum(*Names.all(), name="made"), nullable=False)
    span: Mapped[Span] = mapped_column(SAEnum(Span, name="span", values_callable=lambda all: [one.value for one in all]))
    places = Column(ARRAY(SAEnum("home", "work", name="place")))
    # The database gets "1", and not 1.
    rank = Column(SAEnum(Rank, values_callable=lambda all: [str(one.value) for one in all]))
    day = Column(SAEnum(Day, name="week_day").with_variant(String(3), "sqlite"))
    mode = Column(SAEnum(Mode))
    user = Column(Names.USER, Integer)
    position = Column(quoted_name("order", True), Integer)
    version = Column("xmin", String, system=True)
    __token = Column(String)


class OldOrder(Base):
    __tablename__ = "orders"
    __table_args__ = {"schema": "old"}

    id: Mapped[int] = mapped_column(primary_key=True)
    size: Mapped[Literal["BIG", "TINY"]]


class Ticket(Base):
    __tablename__ = "tickets"

    state = Column(SAEnum("open", "closed", name="state"), nullable=False)


# This is not the table of the same name in `public`.
auth_users = Table("users", Base.metadata, Column("email", String), schema="auth")


class Created:
    created_at = Column(String, nullable=False)


class Person(Base, Created):
    __tablename__ = "person"

    id = Column(Integer, primary_key=True)


class Engineer(Person, Created):
    __tablename__ = "engineer"

    id = Column(Integer, ForeignKey("person.id"), primary_key=True)
    skill = Column(String)


class Model(db.Model):
    __abstract__ = True

    id = db.Column(db.Integer, primary_key=True)


class Content(Model):
    title = db.Column(db.String(100))


class Post(Content):
    __tablename__ = "post"

    id = db.Column(db.Integer, db.ForeignKey("content.id"), primary_key=True)
    body = db.Column(db.Text)


class Parent(Base):
    __table__ = Table("parent", Base.metadata, Column("id", Integer, primary_key=True), Column("about", String))

    about: Mapped[Optional[str]]


class Child(Parent):
    __tablename__ = "child"

    id = Column(Integer, ForeignKey("parent.id"), primary_key=True)
    name = Column(String)


class Common:
    name = Column(String, nullable=False)


class One(Common):
    pass


class Two(Common):
    name = Column(String)


class Diamond(One, Two, Base):
    __tablename__ = "diamond"

    id = Column(Integer, primary_key=True)

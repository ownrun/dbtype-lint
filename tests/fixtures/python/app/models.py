from typing import Annotated, Literal

import sqlalchemy as sa
from sqlalchemy.orm import Mapped, column_property, deferred, mapped_column, relationship

from app import kinds, types
from app.base import Base, Created, Feels, NamedAfterClass
from app.kinds import Mood, MOODS

PETS = "pets"
key = Annotated[int, mapped_column(primary_key=True)]


class Pet(Feels, Created):
    __tablename__ = PETS
    __table_args__ = {"schema": "public"}

    id: Mapped[key]
    mood: Mapped[Mood] = mapped_column(
        sa.Enum(Mood, name="mood", values_callable=lambda moods: [one.value for one in moods])
    )
    told: Mapped[Mood]
    own: Mapped[Mood] = mapped_column(types.MoodText())
    given = deferred(sa.Column(sa.Enum(*[one.value for one in kinds.Mood], name="given")))
    listed = sa.Column(sa.Enum(*MOODS, name="listed"))
    shared = sa.Column(types.SharedMood)
    species: Mapped[str]
    unclear = sa.Column(sa.Enum(Mood, values_callable=lambda moods: [one.value.upper() for one in moods]))
    # Without a type in the database, `mood` stays what it is.
    plain = sa.Column(sa.Enum(Mood, name="mood", native_enum=False))
    # Not the one of `Feels`.
    hidden: Mapped[Mood] = mapped_column(sa.Text)
    # No columns.
    owner: Mapped["Owner"] = relationship()
    loud: Mapped[bool] = column_property(sa.func.length(species) > 3)

    __mapper_args__ = {"polymorphic_on": "species"}


class Cat(Pet):
    # The table is the one of `Pet`, and other pets have NULL here.
    species: Mapped[Literal["cat"]] = mapped_column(use_existing_column=True)
    lives: Mapped[int]


class Dog(Pet):
    bark: Mapped[str]
    gone: Mapped[str | None]


class Bird(Pet):
    __tablename__ = "birds"

    id: Mapped[int] = mapped_column(sa.ForeignKey("pets.id"), primary_key=True)
    wings: Mapped[Mood] = mapped_column(sa.String)


class OrderItem(db.Model):
    id = db.Column(db.Integer, primary_key=True)
    state = db.Column(db.Enum(Mood))


class Named(NamedAfterClass, Base):
    state: Mapped[Mood]
    missing: Mapped[str]


class Unknown(Base):
    # It could be any table.
    __tablename__ = make_name("unknown")

    id: Mapped[key]
    nothing: Mapped[str]

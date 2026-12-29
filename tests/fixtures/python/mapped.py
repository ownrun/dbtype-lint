import enum

import sqlalchemy
from sqlalchemy.orm import DeclarativeBase, Mapped


class Mood(enum.Enum):
    HAPPY = "happy"
    SAD = "sad"


class Base(DeclarativeBase):
    type_annotation_map = {
        enum.Enum: sqlalchemy.Enum(enum.Enum, values_callable=lambda all: [one.value for one in all])
    }


class Pet(Base):
    __tablename__ = "pets"

    own: Mapped[Mood]

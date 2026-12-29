"""The table of this time."""

revision = "1"
down_revision = None


class Person(Base):
    __tablename__ = "person"

    first_name = Column(String)

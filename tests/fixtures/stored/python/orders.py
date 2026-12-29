import sqlalchemy as sa
from sqlalchemy.orm import Mapped, mapped_column

metadata = sa.MetaData()


class Order(Base):
    """
    UPDATE orders SET status = 'only_words';
    """

    __tablename__ = "orders"

    id: Mapped[int] = mapped_column(primary_key=True)
    note: Mapped[str]
    # The database has a default.
    color: Mapped[str]
    nickname: Mapped[str | None]
    # Python has no largest number.
    amount: Mapped[int]
    shipped_at = sa.Column(sa.TIMESTAMP, nullable=False)
    filled = sa.Column(sa.Text, nullable=False)


parcels = sa.Table(
    "parcels",
    metadata,
    sa.Column("id", sa.BigInteger, primary_key=True),
    sa.Column("size", sa.String),
    sa.Column("weight", sa.Integer, nullable=False),
    sa.Column("gone", sa.String(3)),
    sa.Column(NAME_FROM_ELSEWHERE, sa.String),
)


def run(session, cursor, name):
    session.execute(
        sa.text(
            """
            SELECT id
            FROM orders
            WHERE status = 'lost'"""
        )
    )
    cursor.execute("UPDATE orders SET " "status = 'sent' WHERE id = %(id)s", {"id": 1})
    cursor.execute(f"SELECT id FROM orders WHERE id = {name} AND totl > %s", (5,))
    # Only the driver for SQLite takes `?`.
    cursor.execute("INSERT INTO crates (code) VALUES (?)", ("a",))
    cursor.execute("INSERT INTO crates (code) VALUES (%s)", ("a",))
    # The driver fills these in.
    cursor.execute("SELECT id FROM orders WHERE amount>%s AND amount<=%(most)s", (5,))
    cursor.execute("SELECT id FROM orders WHERE status = '%(status)s'" % {"status": "new"})
    # The driver makes one `%` of it.
    cursor.execute("SELECT id FROM orders WHERE status = '%%' AND id = %s", (5,))
    # dbtype-lint: ignore unknown-column
    cursor.execute("""\
        SELECT id, gone FROM orders
    """)
    cursor.execute("""\
        SELECT id, gone FROM orders -- dbtype-lint: ignore unknown-column
    """)
    cursor.execute(f"SELECT id FROM {name} WHERE status = 'unclear'")

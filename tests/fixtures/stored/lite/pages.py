async def hosted(pool, book):
    return await pool.fetch("SELECT id, number FROM pages WHERE book_id = $1", book)


def on_server(cursor, book):
    cursor.execute("SELECT id, number FROM pages WHERE book_id = %s", (book,))


def local(cursor, page):
    cursor.execute("SELECT number FROM pages WHERE id = ?", (page,))

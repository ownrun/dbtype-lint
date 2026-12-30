def with_last_gift(orders):
    # Django puts this into its own query, which has the table store_order.
    return orders.extra(
        select={"last": "SELECT text FROM store_gift WHERE order_ptr_id = store_order.id"}
    )


def broken(cursor):
    cursor.execute("SELECT text FROM store_gift WHERE order_ptr_id = store_order.id")

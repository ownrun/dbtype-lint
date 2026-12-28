package store;

import jakarta.persistence.*;
import java.time.Instant;
import org.springframework.data.jpa.repository.Query;

@Entity
@Table(name = "orders")
class Order {
    @Id long id;
    String note;
    String color;
    String nickname;
    @Column(name = "amount") int amount;
    @Column(name = "small") Integer small;
    @Column(name = "shipped_at") long shippedAt;
    @Column(name = "gone") String gone;
    @Transient String missing;
}

interface Orders {
    @Query("select o from Orders o where o.status = 'jpql'")
    Order jpql();

    @Query(value = """
        SELECT id
        FROM orders
        WHERE status = 'lost'
        """, nativeQuery = true)
    Order lost();

    default void send(EntityManager all) {
        all.createNativeQuery("UPDATE orders SET status = 'sent'");
        all.createQuery("UPDATE orders SET status = 'also_jpql'");
    }
}

package shop;

import jakarta.persistence.*;
import jakarta.validation.constraints.*;
import java.util.List;

@Entity
@Table(name = Tables.ORDERS)
public class Order {
    @Id
    private long id;
    @Enumerated(EnumType.STRING)
    private Status status;
    @Convert(converter = SizeConverter.class)
    private Size size;
    @Enumerated(EnumType.STRING)
    private Color color;
    private Level level;
    @Column(name = "note")
    @Size(max = 5)
    private String remark;
    @Size(max = 4)
    private String label;
    @PositiveOrZero
    private int flags;
    private Source source;
    @Convert(converter = KindConverter.class)
    private Kind kind;
    @Transient
    private Color unit;
    @OneToMany
    private List<Order> code;

    enum Status { new_, paid, sent }

    enum Color { red, blue, GREEN }

    enum Level { LOW, NORMAL, HIGH, URGENT }

    enum Source { WEB, APP }

    /** Code could write the names or the texts, and both have a value of the rule. */
    enum Kind {
        a("b"),
        c("x");

        Kind(String text) {}
    }
}

/** The enum of an SQL type can be in another class. */
class Events {
    enum OrderStatus {
        NEW("new"), PAID("paid"), SENT("sent"), LOST("lost");

        private final String text;

        OrderStatus(String text) {
            this.text = text;
        }
    }
}

class Tables {
    static final String ORDERS = "orders";
}

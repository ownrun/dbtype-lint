package shop;

import jakarta.persistence.*;
import jakarta.validation.constraints.Pattern;

@Entity
@Table(name = "orders")
public class Order {
    @Id
    private Long id;

    @Enumerated(EnumType.STRING)
    private Status status;

    // Without `EnumType.STRING`, JPA stores the position: 0, 1, 2 or 3.
    @Enumerated
    private Priority priority;

    @Pattern(regexp = "[A-Z]{2}[0-9]{4,5}")
    private String code;

    // Hibernate cannot put NULL into an `int`.
    private int weight;

    public enum Status { NEW, PAID, SENT }

    public enum Priority { LOW, NORMAL, HIGH, URGENT }
}

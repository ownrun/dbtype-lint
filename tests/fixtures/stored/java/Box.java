package store;

import jakarta.persistence.*;

/** Its fields are columns of each entity below it. */
@MappedSuperclass
abstract class Base<T> extends Named {
    @Id
    private T id;
    private int amount;
    @Enumerated(EnumType.STRING)
    private Kind kind;
    private long half;

    enum Kind { big, large }
}

/** JPA does not store the fields of a class without an annotation. */
class Named {
    @Column(name = "label")
    String label;
}

@Entity
@Table(name = "boxes")
class Box extends Base<Long> {
    /** The database computes it. */
    private int twice;
    private Long half;
}

/** Here the columns have other names. */
@Entity
@Table(name = "other_boxes")
@AttributeOverride(name = "amount", column = @Column(name = "count"))
class OtherBox extends Base<Long> {
    private Long none;
}

/** The same table again, which gives no finding twice. */
@Entity
@Table(name = "boxes")
class BoxInfo extends Base<Long> {
    private Long half;
}

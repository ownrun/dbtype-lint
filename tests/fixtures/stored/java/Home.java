package store;

import jakarta.persistence.*;

@Embeddable
class Place {
    private int size;
    private Integer height;
}

/** JPA reads the methods here. */
@Entity
@Table(name = "homes")
class Home {
    private Long id;
    private Kind hidden;

    enum Kind { flat, house }

    @Id
    public Long getId() {
        return id;
    }

    @Enumerated(EnumType.STRING)
    public Kind getKind() {
        return hidden;
    }

    @Column(name = "room_count")
    public int getRooms() {
        return 1;
    }

    @Transient
    public int getOther() {
        return 1;
    }
}

@Entity
@Table(name = "homes")
class HomeSizes extends Sized {
    @Id
    private Long id;

    @Embedded
    @AttributeOverride(name = "size", column = @Column(name = "home_size"))
    private Place home;

    @AttributeOverrides({
        @AttributeOverride(name = "size", column = @Column(name = "work_size")),
        @AttributeOverride(name = "height", column = @Column(name = "room_count"))
    })
    private Place work;
}

@MappedSuperclass
class Sized {
    private int size;
}

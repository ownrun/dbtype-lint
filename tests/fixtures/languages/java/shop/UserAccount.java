package shop;

import jakarta.persistence.*;
import other.Theme;

@Entity
@Table(name = "user_accounts")
class UserAccount {
    /** JPA reads the methods here, so the fields say nothing. */
    private Role roleName;

    @Enumerated(EnumType.STRING)
    Role getRoleName() {
        return roleName;
    }

    enum Role { wrong }
}

@Entity(name = "people")
class Person {
    @Pattern(regexp = "[a-z][a-z0-9_]{2,9}")
    String handle;
    @NotBlank
    @Handle
    String motto;
    @Min(0) @Max(120)
    short age;
    byte[] digest;
    Theme plan;
    Optional<Slug> zip;
}

record Slug(String value) {
    Slug {
        if (value.length() != 5) throw new IllegalArgumentException();
    }
}

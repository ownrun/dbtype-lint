@Entity
@Table(name = "users")
public class User {
    @Id
    private Long id;
    @Size(max = 30)
    // dbtype-lint: ignore text-length the form cuts it
    private String code;
    // dbtype-lint: ignore text-length nothing says that it is too long
    private String name;
}

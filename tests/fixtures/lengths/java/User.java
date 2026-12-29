@Entity
@Table(name = "users")
public class User {
    @Id
    private Long id;
    @Size(max = 30)
    private String code;
    @Size(max = 20)
    private String name;
    @Pattern(regexp = "^[a-z]{1,40}$")
    private String slug;
    @Enumerated(EnumType.STRING)
    private Status status;
    @NotEmpty
    private String title;
    @Email
    @Size(max = 50)
    private String email;
    private String nick;
    @Size(max = 500)
    private String note;
}

enum Status { NEW, IN_PROGRESS }

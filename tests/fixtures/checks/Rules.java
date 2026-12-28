import jakarta.persistence.*;
import jakarta.validation.constraints.*;
import org.hibernate.validator.constraints.Length;

/**
 * Fields with the checks of Jakarta Validation. `run.sh` asks Hibernate Validator which values pass.
 * `Part...`: the linter cannot read a check, or it counts an emoji twice, so it may only accept more.
 */
@Entity
public class Rules {
    static final int MOST = 3;
    static final String SLUG = "[a-z][a-z0-9-]*";

    @Size(min = 1, max = 3) String PartSize;
    @Size(max = MOST) @NotNull String PartMost;
    @Size(min = 2) String PartLeast;
    @Length(min = 2, max = 4) String PartLength;
    @NotEmpty String filled;
    @NotBlank String inked;
    @NotBlank @Size(max = 2) String PartBoth;
    @Pattern(regexp = SLUG) String slug;
    @Pattern(regexp = "^[a-z]+$") String anchored;
    @Pattern(regexp = "a|b|ab") String either;
    @Pattern(regexp = "\\w+") String word;
    @Pattern(regexp = "\\d{1,3}") String digits;
    @Pattern(regexp = ".") String one;
    @Pattern(regexp = ".*b.*") String holds;
    @Pattern(regexp = "[^a]") String other;
    @Pattern(regexp = "a\\sb") String spaced;
    @Pattern(regexp = "\\S+") String solid;
    @Pattern(regexp = "[\\s-]*") String blanks;
    @Pattern(regexp = "(?:a|k)?\\-?") String group;
    @Pattern(regexp = "[a-z&]{2,}") String and;
    @Column(name = "amount") @Min(1) @Max(100) int amount;
    @Positive int positive;
    @PositiveOrZero int natural;
    @Negative int below;
    @NegativeOrZero int under;
    @Min(value = -1L) int minus;
    @Size(min = 1) @Email String PartEmail;
    @Size(max = 3) @Pattern(regexp = "[a-z&&[^b]]+") String PartInter;
    @Size(max = 3) @Pattern(regexp = "[a-z]+", flags = Pattern.Flag.CASE_INSENSITIVE) String PartFlags;
    @NotEmpty @Pattern(regexp = "a++b*") String PartPossessive;
    @NotEmpty @Pattern(regexp = "(?i)abc") String PartInline;
    @NotEmpty @Pattern(regexp = "\\p{Lower}+") String PartClass;
}

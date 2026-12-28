import java.util.Locale;
import java.util.Objects;
import java.util.regex.Pattern;

// Classes with one value that check it. `run.sh` asks Java which values they take.
// `Part...`: the linter cannot read a step, or it counts an emoji twice. `Not...`: it does not judge.

record PartShort(String value) {
    PartShort {
        if (value == null || value.length() > 3) {
            throw new IllegalArgumentException("too long");
        }
    }
}

record Inked(String value) {
    static final String WHY = "blank";

    Inked {
        Objects.requireNonNull(value, "value");
        // A comment between the steps
        if (value.isBlank()) throw new IllegalArgumentException(WHY);
    }

    static Inked of(String value) {
        return new Inked(value.trim());
    }
}

record Slug(String value) {
    private static final Pattern SLUG = Pattern.compile("[a-z][a-z0-9-]*");

    Slug {
        if (!SLUG.matcher(value).matches()) throw new IllegalArgumentException();
    }

    @Override
    public String toString() {
        return value;
    }
}

record Code(String value) {
    static final String FORM = "[A-Z]\\d+";

    Code {
        if (!value.matches(FORM)) {
            throw new IllegalArgumentException();
        } else if (value.endsWith("2") || value.equals("A1234")) {
            throw new IllegalArgumentException();
        }
    }
}

record Word(String value) {
    Word {
        if (!Pattern.matches("\\w+", value) || !(value.contains("b"))) throw new IllegalArgumentException();
    }
}

record Filled(String value) {
    Filled(String value) {
        if (value.isEmpty() || value.startsWith(" ")) throw new IllegalArgumentException();
        this.value = value;
    }

    Filled(int number) {
        this("" + number);
    }
}

final class Percent {
    private static final int MOST = 100;
    private final int value;

    public Percent(int number) {
        super();
        this.value = number;
        if (0 > number || this.value > MOST) throw new IllegalArgumentException();
    }

    int value() {
        return value;
    }
}

record Level(int value) {
    Level {
        if (value != 1 && value != 2 && !(value >= 50 && value < 100)) throw new IllegalArgumentException();
    }
}

record PartStep(String value) {
    PartStep {
        if (value.isEmpty()) throw new IllegalArgumentException();
        check(value);
    }

    static void check(String value) {
        if (value.equals("abc")) throw new IllegalArgumentException();
    }
}

record PartObject(String value) {
    PartObject {
        if (value == "abc" || value.isEmpty()) throw new IllegalArgumentException();
    }
}

record PartFlags(String value) {
    static final Pattern FORM = Pattern.compile("[a-z]+", Pattern.CASE_INSENSITIVE);

    PartFlags {
        if (value.isEmpty() || !FORM.matcher(value).matches()) throw new IllegalArgumentException();
    }
}

record Tidy(String value) {
    Tidy {
        value = value.trim();
        if (value.isEmpty()) throw new IllegalArgumentException();
    }
}

final class Lower {
    private final String value;

    Lower(String text) {
        this.value = text.strip().toLowerCase(Locale.ROOT);
        if (value.startsWith("b")) throw new IllegalArgumentException();
    }
}

record Upper(String value) {
    Upper {
        Objects.requireNonNull(value);
        value = value.toUpperCase();
    }
}

/** It checks the text before the change. */
record NotFirst(String value) {
    NotFirst {
        if (value.isEmpty()) throw new IllegalArgumentException();
        value = value.trim();
    }
}

final class PartOther {
    private final String value;

    PartOther(String text) {
        this.value = text.trim();
        if (text.isEmpty()) throw new IllegalArgumentException();
    }
}

final class NotPublic {
    private final String value;

    private NotPublic(String value) {
        this.value = value;
    }

    static NotPublic of(String value) {
        if (value.isEmpty()) throw new IllegalArgumentException();
        return new NotPublic(value);
    }
}

final class NotFixed {
    private String value;

    NotFixed(String value) {
        if (value.isEmpty()) throw new IllegalArgumentException();
        this.value = value;
    }

    void set(String value) {
        this.value = value;
    }
}

final class NotStored {
    private final String value;

    NotStored(String value) {
        if (value.isEmpty()) throw new IllegalArgumentException();
        this.value = value.concat("!");
    }
}

final class NotOne {
    private final String value;

    NotOne(String value) {
        if (value.isEmpty()) throw new IllegalArgumentException();
        this.value = value;
    }

    NotOne() {
        this.value = "";
    }
}

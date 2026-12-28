package shop;

public enum Size {
    SMALL("small", 1),
    LARGE("large", 2),
    HUGE("huge", 3);

    private final String code;

    Size(String code, int rank) {
        this.code = code;
    }
}

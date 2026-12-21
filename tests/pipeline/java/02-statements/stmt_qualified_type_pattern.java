class C {
    void m() {
        class QualifiedTypePattern {
    sealed interface Result {}
    record Ok(Object value) implements Result {}
    record Err(Exception error) implements Result {}

    String test(Object o) {
        return switch (o) {
            case QualifiedTypePattern.Ok ok -> "ok";
            case QualifiedTypePattern.Err err -> "err";
            default -> "other";
        };
    }
}
    }
}

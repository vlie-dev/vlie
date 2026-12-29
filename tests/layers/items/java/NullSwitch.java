class NullSwitch {
    String test(Object o) {
        return switch (o) {
            case null -> "null";
            case String s -> s;
            default -> "other";
        };
    }
}

class ArrayDeclaratorPattern {
    boolean test(Object value) {
        int fromSwitch = switch (value) {
            case Long a[] -> 1;
            case Double a[][] -> 2;
            default -> 0;
        };
        return fromSwitch > 0 || value instanceof Float a[][];
    }
}

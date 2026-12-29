class C {
    void m() {
        class ArrayTypePattern {
    String test(Object o) {
        return switch (o) {
            case String[] arr -> "string array: " + arr.length;
            case int[] arr -> "int array: " + arr.length;
            case Object[] arr -> "object array";
            default -> "other";
        };
    }
}
    }
}

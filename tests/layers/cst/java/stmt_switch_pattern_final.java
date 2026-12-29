class C {
    void m() {
        class SwitchPatternFinal {
    String test(Object obj) {
        return switch (obj) {
            case final Integer i -> "int: " + i;
            case final String s when s.isEmpty() -> "empty";
            default -> "other";
        };
    }
}
    }
}

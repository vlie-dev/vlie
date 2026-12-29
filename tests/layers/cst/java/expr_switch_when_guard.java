class SwitchWhenGuard {
    int m(Object o) {
        return switch (o) {
            case Integer i when i > 0 -> i;
            case String s when s.length() > 0 -> s.length();
            default -> throw new IllegalArgumentException();
        };
    }
    void stmt(Object o) {
        switch (o) {
            case Integer i when i > 0 -> System.out.println(i);
            case null, default -> {}
        }
    }
}

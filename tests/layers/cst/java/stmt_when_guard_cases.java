class C {
    void m() {
        class WhenGuardCases {
    int arrowCase(Object o, boolean g) {
        return switch (o) {
            case Integer i when g -> i;
            case String s when s.length() > 0 -> s.length();
            default -> 0;
        };
    }
    void colonCase(Object o, boolean g) {
        switch (o) {
            case Integer i when g:
                System.out.println(i);
                break;
            default:
                break;
        }
    }
}
    }
}

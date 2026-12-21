class SwitchGuard {
    int arrowGuard(Object o, boolean flag) {
        return switch (o) {
            case Integer i when i > 0 -> i;
            case String s when flag -> s.length();
            default -> -1;
        };
    }

    void colonGuard(Object o, boolean flag) {
        switch (o) {
            case Integer i when i > 0:
                System.out.println(i);
                break;
            default:
                break;
        }
    }
}

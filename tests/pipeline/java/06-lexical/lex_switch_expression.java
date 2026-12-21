class C {
    void m(int x) {
        String result = switch (x) {
            case 1 -> "one";
            default -> "other";
        };
    }
}

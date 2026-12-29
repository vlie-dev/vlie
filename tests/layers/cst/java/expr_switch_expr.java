class C {
    int x;

    void m() {
        var v = switch (x) { case 1 -> 10; default -> 0; };
    }
}

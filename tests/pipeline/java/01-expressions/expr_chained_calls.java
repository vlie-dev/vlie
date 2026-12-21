class C {
    static class A {
        A b() { return this; }
        int c(int i) { return i; }
    }

    A a;

    void m() {
        var v = a.b().c(1);
    }
}

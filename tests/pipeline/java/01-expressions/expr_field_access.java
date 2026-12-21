class C {
    static class B {
        int c;
    }

    static class A {
        B b;
    }

    A a;

    void m() {
        var v = a.b.c;
    }
}

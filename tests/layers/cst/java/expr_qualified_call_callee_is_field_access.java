class C {
    static class A {
        int foo() { return 0; }
    }

    A a;

    void m() {
        var v = a.foo();
    }
}

class C {
    static class Foo {
        int x;
    }

    Foo foo;

    void m() {
        var v = (foo.x)++;
    }
}

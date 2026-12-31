class MissingMethodRef {
    void f() {
        Object a = Foo::;
        Object b = Foo::new;
    }
}

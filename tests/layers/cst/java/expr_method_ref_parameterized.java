class MethodRefParameterized {
    interface Factory { Object make(); }
    interface ArrayFactory { Object make(int i); }

    void test() {
        Factory f1 = Foo<String>::new;
        Factory f2 = Foo<?>::new;
        ArrayFactory a1 = Foo<?>[]::new;
        ArrayFactory a2 = Foo<? extends String>[]::new;
        Factory f3 = Foo<Integer>::valueOf;
    }
}
class Foo<T> { Foo() {} static <T> Foo<T> valueOf() { return null; } }

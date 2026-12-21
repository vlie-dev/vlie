class C<X> {
    A<B<C<D>>> v;

    static class A<T> {}
    static class B<T> {}
    static class D {}
}

package test;

class Box<T> {}
class A {}
class C {
    <A, B, C> void g(A a, B b, C c) {}
    <U> void h(Box<U> x, Box<A> y) {}
}

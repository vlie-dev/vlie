//! expect: none
//! verdict: javac 27.0.1.1 accept h=764bed96f05109d7
// The nested call's return type `Box<? extends T>` is captured before it
// constrains `U`.
class Box<X> {}

class Holder<X> {}

class A {
    <T> Holder<T> outer(Box<T> box) {
        return inner(widen(box));
    }

    <T> Box<? extends T> widen(Box<T> box) {
        return box;
    }

    <U> Holder<U> inner(Box<U> box) {
        return null;
    }
}

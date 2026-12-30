//! tests: J11006 rigid-enclosing-type-param-functional-overload
//! expect: none
//! varies: the argument is a diamond over the class's own type variable
//! verdict: javac 27.0.1.1 accept h=58e9cb090764e1a3
class Box<E> {}

interface It<E> {}

class Impl<E> implements It<E> {
    Impl(Box<E> box) {}
}

class Performer<I extends Box<E>, E> {
    private void perform(It<E> it) {}

    public void perform(I in) {
        perform(new Impl<>(in));
    }
}

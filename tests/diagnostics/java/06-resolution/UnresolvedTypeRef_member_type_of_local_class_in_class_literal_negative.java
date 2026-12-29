//! tests: J06007 member-type-of-local-class-in-class-literal
//! expect: none
//! verdict: javac 27.0.1.1 accept h=dad40700033522d7
class Literals {
    Object names() {
        class Base<T> {}
        class Outer<O> {
            class Sub<X> extends Base<X> {}
        }
        Object raw = Outer.class;
        return Outer.Sub.class;
    }
}

//! tests: J09020 unadapted-enclosing-type-param-instanceof
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6180f34efd7a8697
class Stream<T> {
    interface Subscriber<X> {}
    class Wrapper<U> implements Subscriber<U> {}
    final class Inner<U> extends Wrapper<U> {}
    void check(Subscriber<T> s) {
        if (s instanceof Inner<?> rs) {
            if (rs == null) {}
        }
    }
}

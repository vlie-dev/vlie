//! tests: J09020 unadapted-enclosing-type-param-instanceof
//! expect: none
//! verdict: javac 25.0.5 accept h=6180f34efd7a8697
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

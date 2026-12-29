//! tests: J08005 unbounded-wildcard-and-a-parameterized-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8ca4f69710d41e15
abstract class Deser<T> {}

class Use {
    boolean run(Deser<Object> a, Deser<?> b) {
        return a != b;
    }
}

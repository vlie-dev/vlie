//! tests: J08007 unbounded-wildcard-to-a-parameterized-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=424fc27c9a068ca1
abstract class Ser<T> {}

abstract class Cont<T> extends Ser<T> {}

class Use {
    @SuppressWarnings("unchecked")
    Ser<Object> run(Cont<?> cont) {
        return (Ser<Object>) cont;
    }
}

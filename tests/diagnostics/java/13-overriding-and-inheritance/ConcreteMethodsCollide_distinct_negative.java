//! tests: J13021 type-argument-keeps-signatures-apart
//! tests: J13022 type-argument-keeps-signatures-apart
//! expect: none
//! verdict: javac 27.0.1.1 accept h=857a04345381c248
class Base<T> {
    void put(T value) { }
    void put(String value) { }
}

class Numbers extends Base<Integer> { }

interface Source<T> {
    byte read(String key);
    char read(T key);
}

interface Keys extends Source<Integer> { }

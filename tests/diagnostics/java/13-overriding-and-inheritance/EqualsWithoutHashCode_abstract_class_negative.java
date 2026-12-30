//! tests: J13016 abstract-class
//! expect: none
//! xlint: overrides
//! verdict: javac 27.0.1.1 accept h=d7b1409cf56cdfdb
abstract class BaseValue {
    int x = 3;

    @Override
    public boolean equals(Object other) {
        return other instanceof BaseValue b && b.x == x;
    }
}

abstract class Equivalence<T> {
    @Override
    public boolean equals(Object other) {
        return other == this;
    }

    abstract boolean same(T a, T b);
}

//! from: guava/ImmutableRangeSet.java
//! tests: J11011 raw-wildcard-witness
//! expect: none
//! verdict: javac 27.0.1.1 accept h=bbd012561b0cd9dc
class RawWildcardWitness {
    static <T extends Comparable<?>> T first(T item) { return item; }

    <C extends Comparable> C select(C item) {
        return RawWildcardWitness.<C>first(item);
    }

    <C extends Comparable, D extends C> D chain(D item) {
        return RawWildcardWitness.<D>first(item);
    }
}

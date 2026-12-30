//! tests: J11011 explicit-type-argument-meets-raw-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a28ca4b9ee64be05
// `Foo` implements raw `Comparable`, which meets `Comparable<Foo>` by
// unchecked conversion, the test javac applies to an explicit type
// argument's bound.
@SuppressWarnings("rawtypes")
class Foo implements Comparable {
    public int compareTo(Object o) {
        return 0;
    }
}
class Util {
    static <T extends Comparable<T>> T max(T a, T b) {
        return a;
    }

    @SuppressWarnings("unchecked")
    Foo use(Foo a, Foo b) {
        return Util.<Foo>max(a, b);
    }
}

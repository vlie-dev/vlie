//! tests: J15038 annotated-type-pattern
//! expect: none
//! verdict: javac 25.0.5 accept h=d2cafacd9acb9714
class Shapes {
    record Point(int x, int y) {}
    boolean test(Object o) {
        return o instanceof Point(@SuppressWarnings("unused") int x, int y) && x > y;
    }
}

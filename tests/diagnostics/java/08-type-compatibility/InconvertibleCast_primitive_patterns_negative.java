//! tests: J08007 primitive-pattern-convertible
//! preview: true
//! expect: none
//! verdict: javac 27.0.1.1 accept h=98cb4f7cb9ba5aeb
class PrimitiveCastabilityValid {
    record Box(Integer x) {}

    boolean checks(Object o, Number n, Integer wi, Character ch, int i) {
        return (o instanceof int a && a > 0)
            || (n instanceof int b && b > 0)
            || (wi instanceof long l && l > 0)
            || (ch instanceof int c && c > 0)
            || (i instanceof Integer)
            || (i instanceof Number)
            || (i instanceof Object)
            || (i instanceof Comparable<?>)
            || (i instanceof double d && d > 0.0)
            || (o instanceof Box(long v) && v > 0);
    }

    <X extends Number> boolean typeVarToInt(X x) {
        return x instanceof int;
    }

    void switchOrder(int i) {
        switch (i) {
            case byte b -> {}
            case double d -> {}
        }
    }
}

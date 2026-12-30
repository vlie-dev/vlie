//! verdict: javac 27.0.1.1 reject h=7ab28a21587d3f2a compiler.err.expected@8:40 compiler.err.expected@13:39
// A component of a record pattern declares a variable, so a type alone is no
// pattern there.
class Components {
    record Pair(Object a, Object b) {}

    boolean matches(Object x) {
        return x instanceof Pair(String, String b); //~ J01006 component-pattern-without-name
    }

    int select(Object x) {
        return switch (x) {
            case Pair(String a, String) -> 1; //~ J01006 component-pattern-without-name
            default -> 2;
        };
    }
}

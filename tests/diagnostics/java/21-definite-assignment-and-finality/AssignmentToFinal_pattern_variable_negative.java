//! tests: J21006 pattern-variable-without-final
//! expect: none
//! verdict: javac 27.0.1.1 accept h=155d3873ecaee78f
// JEP 394 (Pattern Matching for instanceof, final in Java 16) dropped the
// implicit finality that the preview gave pattern variables: a pattern
// variable is an ordinary local and may be reassigned. Only an explicit
// `final` on the pattern makes it single-assignment.
class T {
    interface Node {}
    static class Obj implements Node {}

    Node reassignInstanceofPattern(Node curr, Obj other) {
        if (curr instanceof Obj o) {
            o = other;
            return o;
        }
        return curr;
    }

    int reassignSwitchPattern(Object v) {
        switch (v) {
        case Integer i:
            i = 0;
            return i;
        default:
            return 0;
        }
    }
}

//! tests: J06004 pattern-in-scope-of-switch-guard
//! expect: none
//! verdict: javac 27.0.1.1 accept h=471d08edbcde209a
// JLS 6.3.3: a switch rule's body and a guarded group's statements see what
// the guard introduces when true.
class C {
    int rule(Object o, Object p) {
        return switch (o) {
            case String s when p instanceof Integer i -> s.length() + i;
            default -> 0;
        };
    }

    int group(Object o, Object p) {
        switch (o) {
            case String s when p instanceof Integer i:
                return s.length() + i;
            default:
                return 0;
        }
    }
}

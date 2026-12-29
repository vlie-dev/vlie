//! tests: J05011 name-reused-out-of-scope
//! expect: none
//! verdict: javac 27.0.1.1 accept h=734d49432b775c66
// JLS 6.3.1, 6.3.3: a name may be reused by a pattern variable that is never
// in scope together with the first: in a later case group, in a sibling
// rule, and on the outcomes of `?:` the rule doesn't pair.
class C {
    int laterGroup(Object o, Object p) {
        switch (o) {
            case String s:
                return s.length();
            default:
                if (p instanceof String s) return s.length();
                return 0;
        }
    }

    int siblingRules(Object o) {
        return switch (o) {
            case String v -> v.length();
            case Integer v -> v;
            default -> 0;
        };
    }

    boolean unpairedOutcomes(Object o, Object p, boolean b) {
        return b ? (o instanceof String s) : !(p instanceof String s);
    }
}

//! tests: J06004 pattern-in-scope-of-its-operand
//! expect: none
//! verdict: javac 27.0.1.1 accept h=438d5b8919376ab9
// JLS 6.3.1: `&&` passes its left operand's when-true bindings to its right,
// `||` its when-false bindings, `!` swaps them, parentheses keep them, and
// `?:` gives the true arm the when-true set and the false arm the when-false
// set.
class C {
    boolean and(Object o) {
        return o instanceof String s && s.isEmpty();
    }

    int andAfter(Object o) {
        if (!(o instanceof String s && s.isEmpty())) return 0;
        return s.length();
    }

    int or(Object o) {
        if (!(o instanceof String s) || s.isEmpty()) return 0;
        return s.length();
    }

    int orElse(Object o, boolean x) {
        if (!(o instanceof String s) || x) {
            return 0;
        } else {
            return s.length();
        }
    }

    int conditional(Object o) {
        return o instanceof String s ? s.length() : 0;
    }

    int negatedConditional(Object o) {
        return !(o instanceof String s) ? 0 : s.length();
    }
}

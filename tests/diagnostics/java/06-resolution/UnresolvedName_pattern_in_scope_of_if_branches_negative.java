//! tests: J06004 pattern-in-scope-of-if-branches
//! expect: none
//! verdict: javac 27.0.1.1 accept h=000e5ad1039bff5a
// JLS 6.3.2.2: the then branch sees the condition's when-true bindings and
// the else branch its when-false bindings.
class C {
    int then(Object o) {
        if (o instanceof String s) return s.length();
        return 0;
    }

    int negatedElse(Object o) {
        if (!(o instanceof String s)) {
            return 0;
        } else {
            return s.length();
        }
    }
}

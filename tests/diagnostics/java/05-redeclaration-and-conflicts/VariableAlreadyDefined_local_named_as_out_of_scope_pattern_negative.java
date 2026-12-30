//! tests: J05005 local-named-as-out-of-scope-pattern
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8416f582f36bbe63
// JLS 6.3.2.2: a positive test whose then branch completes normally
// introduces nothing after the `if`, so a local may take the name there.
class C {
    int f(Object o) {
        if (o instanceof String s) {
            o = null;
        }
        String s = "";
        return s.length();
    }
}

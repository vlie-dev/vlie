//! tests: J21001 pattern-names-reused-in-else-if-chain
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0cc70ce9d21cbf20
// JLS 6.3.2.2: each branch of an `else if` chain sees its own condition's
// bindings, so a name every branch binds reads the binding its own test
// assigned.
class C {
    static void use(Object a, Object b) {}

    static void chain(Object expected, Object actual) {
        if (expected instanceof Object[] ea && actual instanceof Object[] aa) {
            use(ea, aa);
        }
        else if (expected instanceof byte[] ea && actual instanceof byte[] aa) {
            use(ea, aa);
        }
        else if (expected instanceof int[] ea && actual instanceof int[] aa) {
            use(ea, aa);
        }
        else {
            use(expected, actual);
        }
    }
}

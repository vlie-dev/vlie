//! tests: J23001 throw-of-field-named-as-out-of-scope-pattern
//! verdict: javac 27.0.1.1 reject h=10b267f72e1ee57e compiler.err.unreported.exception.need.to.catch.or.throw@15:9
// JLS 6.3.2.2: an `if` whose then branch completes normally introduces
// nothing after it, so the `e` assigned in the loop and thrown after it is
// the checked `Exception` field, not the unchecked pattern variable.
class C {
    Exception e = new Exception();

    void m(Object o) {
        if (!(o instanceof RuntimeException e)) { }
        while (o != null) {
            e = new Exception();
            o = null;
        }
        throw e;
//~^ J23001 throw-of-field-named-as-out-of-scope-pattern
    }
}

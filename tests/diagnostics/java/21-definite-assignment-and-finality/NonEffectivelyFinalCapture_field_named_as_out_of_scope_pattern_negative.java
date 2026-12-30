//! tests: J21007 field-named-as-out-of-scope-pattern
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9eeb966bcf933f7e
// JLS 6.3.2.2: an `if` whose then branch completes normally introduces
// nothing after it, so a name its pattern declares names the field there:
// a lambda reading it captures no local, and the assignment after it writes
// the field.
class C {
    String s;

    int f(Object o) {
        if (o instanceof String s) {
            o = null;
        }
        return s.length();
    }

    void g(Object o) {
        if (!(o instanceof String s)) {
            o = null;
        }
        Runnable r = () -> s.length();
        s = "";
    }
}

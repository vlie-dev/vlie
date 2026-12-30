//! verdict: javac 27.0.1.1 reject h=98e06dc1f4b565fe compiler.err.pattern.or.enum.req@7:18
class T {
    enum E { A }
    static final E EA = E.A;
    void m(Object o) {
        switch (o) {
            case EA -> {}
//               ^^ J22012 variable-label-in-pattern-switch
            default -> {}
        }
    }
}

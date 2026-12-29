//! tests: J21001 blank-field-in-class-with-attribution-error
//! verdict: javac 27.0.1.1 reject h=f20720aaf2e8d327 compiler.err.enum.label.must.be.enum.constant@7:18 compiler.err.var.might.not.have.been.initialized@12:20
class T {
    enum E { A }
    void m(E e) {
        switch (e) {
            case EA -> {}
//               ^^ J22015 field-label-in-enum-switch
            default -> {}
        }
    }
    static final E EA;
//~^ J21001
}

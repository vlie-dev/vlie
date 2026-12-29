//! verdict: javac 27.0.1.1 reject h=2ba9110ddd5d8248 compiler.err.enum.label.must.be.enum.constant@7:18
class T {
    enum E { A }
    static final E EA = E.A;
    void m(E e) {
        switch (e) {
            case EA -> {}
//               ^^ J22015 field-label-in-enum-switch
            default -> {}
        }
    }
}

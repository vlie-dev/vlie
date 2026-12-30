//! release: 20
//! verdict: javac 27.0.1.1 reject h=fc35d473ceedea69 compiler.err.enum.label.must.be.unqualified.enum@7:19
class T {
    enum E { A, B }
    void m(E e) {
        switch (e) {
            case E.A:
//               ^^^ J22014 qualified-enum-label-below-21
                System.out.println("A");
        }
    }
}

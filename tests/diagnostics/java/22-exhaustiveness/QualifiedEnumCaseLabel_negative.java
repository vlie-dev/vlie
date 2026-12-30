//! tests: J22014 qualified-enum-label-at-21
//! expect: none
//! release: 21
//! verdict: javac 27.0.1.1 accept h=4f678180216ad656
class T {
    enum E { A, B }
    void m(E e) {
        switch (e) {
            case E.A:
                System.out.println("A");
        }
    }
}

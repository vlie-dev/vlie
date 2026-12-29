//! tests: J06004 enum-case-label-beside-same-named-field
//! expect: none
//! verdict: javac 27.0.1.1 accept h=27f13936a98805c4
class SwitchCaseSameNameIsClean {
    enum E { A }

    static int A = 1;

    int f(E e) {
        switch (e) {
            case A:
                return 1;
            default:
                return 0;
        }
    }
}

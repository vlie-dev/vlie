//! tests: J06004 local-enum-constant
//! expect: none
//! verdict: javac 27.0.1.1 accept h=fc06f8769f9bdbcd
class Selectors {
    int local() {
        enum Local { ONE, TWO }
        Local local = Local.ONE;
        switch (local) {
            case ONE:
                return 1;
            default:
                return 2;
        }
    }
}

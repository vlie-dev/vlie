//! tests: J50002 off-by-default
//! expect: none
//! verdict: javac 25.0.5 accept h=70a0788d75949fe1
// J50002 and J50003 are off until the configuration turns them on.
class UnusedLocalVariable_off_by_default_negative {
    int f() {
        int unused = 1;
        int x = 1;
        x = 2;
        return x;
    }
}

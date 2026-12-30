//! tests: J14024 local-class-of-an-unsealed-supertype
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4cd354632a36e5ec
sealed interface Shape permits Open {}

non-sealed interface Open extends Shape {}

class Use {
    void f() {
        class Local implements Open {}
        Open o = new Open() {};
    }
}

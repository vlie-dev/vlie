//! tests: J29001 off-by-default
//! expect: none
//! verdict: javac 27.0.1.1 accept h=40c33b7b8dddf49d
class Checks {
    void run(int x) {
        if (x > 1) ;
    }
}

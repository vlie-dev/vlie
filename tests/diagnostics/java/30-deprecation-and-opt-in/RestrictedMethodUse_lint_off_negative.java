//! tests: J30004 restricted-lint-off-by-default
//! expect: none
//! verdict: javac 27.0.1.1 accept h=77f160bada988753
class Native {
    void run() {
        System.loadLibrary("x");
    }
}

//! tests: J06004 annotation-value-in-body
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f2dcbb60bb92d8ad
@interface Mark { int value(); }

class Outer {
    void run() {
        class Local {
            static final int LIMIT = 7;

            @Mark(LIMIT) int field;
        }
    }
}

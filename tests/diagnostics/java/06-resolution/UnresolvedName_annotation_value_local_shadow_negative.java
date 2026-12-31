//! tests: J06004 annotation-value-in-body
//! expect: none
//! verdict: javac 27.0.1.1 accept h=fa50d8415503eb0c
@interface Mark { int value(); }

class Outer {
    void run(int limit) {
        class Local {
            static final int limit = 7;

            @Mark(limit) int field;
        }
    }
}

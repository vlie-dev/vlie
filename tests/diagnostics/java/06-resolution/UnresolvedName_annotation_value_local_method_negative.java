//! tests: J06004 annotation-value-in-body
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3bb82f9381c1f271
@interface Mark { int value(); }

class Outer {
    void run() {
        final int offset = 1;
        class Local {
            static final int LIMIT = 7;

            @Mark(LIMIT + offset) void apply() {}
        }
    }
}

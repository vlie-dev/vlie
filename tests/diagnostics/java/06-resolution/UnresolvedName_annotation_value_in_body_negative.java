//! tests: J06004 annotation-value-in-body
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8d001086cab2acfc
@interface Mark { int value(); }
class Body {
    static final int FIELD = 1;
    void m() {
        final int LOCAL = 2;
        @Mark(LOCAL) int a = 0;
        @Mark(FIELD) int b = 0;
        @Mark(Body.FIELD) int c = 0;
        @Mark(LOCAL + FIELD) class Local {}
        @Mark(Integer.MAX_VALUE) int d = 0;
        new Object() {
            void n() {
                @Mark(LOCAL) int e = 0;
            }
        };
    }
}

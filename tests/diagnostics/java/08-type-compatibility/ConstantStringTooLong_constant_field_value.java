//! tests: J08040 constant-field-value
//! tests: J08040 once-per-class
//! verdict: javac 27.0.1.1 reject h=c09f1da2eb09eb11 compiler.err.limit.string@20:35
// A13 is 81,920 characters long; javac reports the first such string of a
// class only, so the method's is not reported.
class LimitStr {
    static final String A0 = "0123456789";
    static final String A1 = A0 + A0;
    static final String A2 = A1 + A1;
    static final String A3 = A2 + A2;
    static final String A4 = A3 + A3;
    static final String A5 = A4 + A4;
    static final String A6 = A5 + A5;
    static final String A7 = A6 + A6;
    static final String A8 = A7 + A7;
    static final String A9 = A8 + A8;
    static final String A10 = A9 + A9;
    static final String A11 = A10 + A10;
    static final String A12 = A11 + A11;
    static final String A13 = A12 + A12;
//~^ J08040 constant-field-value
    String m() { return A12 + A12 + "x"; }
}

//! tests: J08040 local-variable-value
//! tests: J08040 nested-class-field-value
//! verdict: javac 27.0.1.1 reject h=e1189b2ca9a62d19 compiler.err.limit.string@19:24 compiler.err.limit.string@24:24
class Local {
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
    void m() {
        String s = A12 + A12;
//~^ J08040 local-variable-value
        System.out.println(s);
    }
    static class Nested {
        String t = A12 + A12;
//~^ J08040 nested-class-field-value
    }
}

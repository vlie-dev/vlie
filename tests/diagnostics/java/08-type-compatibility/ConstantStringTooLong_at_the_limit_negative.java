//! tests: J08040 at-the-limit
//! tests: J08041 at-the-limit
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9978f0ba8105833a
// S is 65,534 characters, one under the limit; W is 20,480 characters of
// three bytes each, 61,440 bytes.
class AtLimit {
    static final String A0 = "x";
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
    static final String A14 = A13 + A13;
    static final String A15 = A14 + A14;
    static final String S = A15 + A14 + A13 + A12 + A11 + A10 + A9 + A8 + A7 + A6 + A5 + A4 + A3 + A2 + A1;
    static final String B0 = "一";
    static final String B1 = B0 + B0;
    static final String B2 = B1 + B1;
    static final String B3 = B2 + B2;
    static final String B4 = B3 + B3;
    static final String B5 = B4 + B4;
    static final String B6 = B5 + B5;
    static final String B7 = B6 + B6;
    static final String B8 = B7 + B7;
    static final String B9 = B8 + B8;
    static final String B10 = B9 + B9;
    static final String B11 = B10 + B10;
    static final String B12 = B11 + B11;
    static final String B13 = B12 + B12;
    static final String B14 = B13 + B13;
    static final String W = B14 + B12;
}

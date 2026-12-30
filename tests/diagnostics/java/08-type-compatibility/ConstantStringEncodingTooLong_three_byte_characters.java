//! tests: J08041 three-byte-characters
//! verdict: javac 27.0.1.1 reject h=a10cdedfdfaefcec compiler.err.limit.string.overflow@5:1
// B12 is 40,960 characters, under the 65,535 a string may have, but each
// takes three bytes in the class file.
class Overflow {
//~^ J08041 three-byte-characters
    static final String B0 = "一一一一一一一一一一";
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
}

//! tests: J00003 non-ascii-digit-in-each-part
//! verdict: javac 27.0.1.1 reject h=84f161681d4d4020 compiler.err.illegal.nonascii.digit@4:17 compiler.err.illegal.nonascii.digit@6:18 compiler.err.illegal.nonascii.digit@8:25 compiler.err.illegal.nonascii.digit@10:25 compiler.err.illegal.nonascii.digit@12:17 compiler.err.illegal.nonascii.digit@14:20 compiler.err.illegal.nonascii.digit@16:18
class A {
    int start = ٤;
             // ^ J00003 non-ascii-digit-in-each-part
    int later = 1٤;
             // ^ J00003 non-ascii-digit-in-each-part
    double fraction = 1.٤;
                   // ^ J00003 non-ascii-digit-in-each-part
    double exponent = 1e٤;
                   // ^ J00003 non-ascii-digit-in-each-part
    int hex = 0x٤;
           // ^ J00003 non-ascii-digit-in-each-part
    int binary = 0b١;
              // ^ J00003 non-ascii-digit-in-each-part
    int octal = 0٤;
             // ^ J00003 non-ascii-digit-in-each-part
}

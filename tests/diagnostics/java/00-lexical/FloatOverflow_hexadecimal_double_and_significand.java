//! verdict: javac 27.0.1.1 reject h=9160ce632cb24a95 compiler.err.fp.number.too.large@3:16 compiler.err.fp.number.too.small@5:16 compiler.err.fp.number.too.small@7:16 compiler.err.fp.number.too.small@9:15
class A {
    double a = 0x1.fffffffffffff8p1023;
    //         ^^^^^^^^^^^^^^^^^^^^^^^ J00029 hex-double-above-max
    double b = 0x1p-1075;
    //         ^^^^^^^^^ J00030 hex-double-rounds-to-zero
    double c = 0x0.ep-2000;
    //         ^^^^^^^^^^^ J00030 hex-letter-significand
    float d = 0X0.EP-2000F;
    //        ^^^^^^^^^^^^ J00030 hex-letter-significand
}

//! verdict: javac 27.0.1.1 reject h=717495572519ff7c compiler.err.fp.number.too.large@3:15 compiler.err.fp.number.too.small@5:15 compiler.err.fp.number.too.small@7:16 compiler.err.fp.number.too.large@9:16 compiler.err.fp.number.too.small@11:16 compiler.err.int.number.too.large@13:13
class A {
    float a = 0x1p\u0031\u0032\u0038f;
    //        ^^^^^^^^^^^^^^^^^^^^^^^ J00029 escaped-hex-overflow
    float b = 0x1p-\u0031\u0035\u0030f;
    //        ^^^^^^^^^^^^^^^^^^^^^^^^ J00030 escaped-hex-underflow
    double c = 0x0.\u0065p-2000;
    //         ^^^^^^^^^^^^^^^^ J00030 escaped-hex-underflow
    double d = 1e\u0033\u0030\u0039;
    //         ^^^^^^^^^^^^^^^^^^^^ J00029 escaped-decimal-overflow
    double e = 1e-\u0033\u0032\u0035;
    //         ^^^^^^^^^^^^^^^^^^^^^ J00030 escaped-decimal-underflow
    int f = 214748364\u0038;
    //      ^^^^^^^^^^^^^^^ J00028 escaped-integer-above-range
}

//! tests: J00029 hex-max-finite
//! tests: J00030 hex-subnormal
//! tests: J00030 hex-zero-significand
//! tests: J00029 escaped-hex-max-finite
//! tests: J00030 escaped-zero-significand
//! tests: J00028 escaped-integer-in-range
//! expect: none
//! verdict: javac 27.0.1.1 accept h=25651f43964ffce0
class A {
    float a = 0x1.fffffep127f;
    double b = 0x1.fffffffffffffp1023;
    float c = 0x1p-149f;
    double d = 0x1p-1074;
    double e = 0x0p-9999;
    float f = 0x1.fffffep\u0031\u0032\u0037f;
    float g = 0x\u0030p-9999f;
    double h = 0\u002e0e-1000;
    int i = 214748364\u0037;
    long j = 0x\u0065L;
}

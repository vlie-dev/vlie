//! verdict: javac 27.0.1.1 reject h=8b17373e514e4ba8 compiler.err.fp.number.too.large@3:15 compiler.err.fp.number.too.small@5:15
class A {
    float a = 0x1.ffffffp127f;
    //        ^^^^^^^^^^^^^^^ J00029 hex-float-above-max
    float b = 0x1p-150f;
    //        ^^^^^^^^^ J00030 hex-float-rounds-to-zero
    float c = 0x1.fffffep127f;
    float d = 0x1p-149f;
}

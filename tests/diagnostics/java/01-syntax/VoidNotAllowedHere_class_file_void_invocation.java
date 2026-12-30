//! tests: J01072 class-file-void-invocation
//! verdict: javac 27.0.1.1 reject h=3a067e6d1da2d030 compiler.err.void.not.allowed.here@4:30
class Operands {
    int value = 1 + System.gc(); //~ J01072 class-file-void-invocation
}

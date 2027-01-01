//! tests: J08041 long-operand
//! verdict: javac 27.0.1.1 reject h=3d9e5d0ed255e5af compiler.err.limit.string.overflow@5:1
// A constant operand of a concatenation that isn't constant is part of its
// recipe, so only the class file's writer finds it too long.
class LongOperand {
//~^ J08041 long-operand
    static final String S16 = "0123456789abcdef";
    static final String S256 = S16 + S16 + S16 + S16 + S16 + S16 + S16 + S16
        + S16 + S16 + S16 + S16 + S16 + S16 + S16 + S16;
    static final String S4096 = S256 + S256 + S256 + S256 + S256 + S256 + S256 + S256
        + S256 + S256 + S256 + S256 + S256 + S256 + S256 + S256;
    static final String BLOCK = S4096 + S4096 + S4096 + S4096 + S4096
        + S4096 + S4096 + S4096 + S4096 + S4096;

    void m(String text) {
        text += BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK;
    }
}

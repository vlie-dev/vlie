//! tests: J08041 concatenation-recipe
//! verdict: javac 27.0.1.1 reject h=d6da8c5ac8c9d924 compiler.err.limit.string.overflow@5:1
// No constant here is 65,535 characters long, and javac loads none: the
// constant operands of a concatenation are one string of 81,920 bytes.
class Recipe {
//~^ J08041 concatenation-recipe
    static final String S16 = "0123456789abcdef";
    static final String S256 = S16 + S16 + S16 + S16 + S16 + S16 + S16 + S16
        + S16 + S16 + S16 + S16 + S16 + S16 + S16 + S16;
    static final String S4096 = S256 + S256 + S256 + S256 + S256 + S256 + S256 + S256
        + S256 + S256 + S256 + S256 + S256 + S256 + S256 + S256;
    static final String BLOCK = S4096 + S4096 + S4096 + S4096 + S4096
        + S4096 + S4096 + S4096 + S4096 + S4096;

    String m(String text) {
        return BLOCK + text + BLOCK;
    }
}

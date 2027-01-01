//! tests: J08041 pattern-switch-label
//! verdict: javac 27.0.1.1 reject h=0446079bebe8de80 compiler.err.limit.string.overflow@5:1
// A pattern switch gives its labels to a bootstrap method, which only the
// class file's writer checks.
class PatternSwitch {
//~^ J08041 pattern-switch-label
    static final String S16 = "0123456789abcdef";
    static final String S256 = S16 + S16 + S16 + S16 + S16 + S16 + S16 + S16
        + S16 + S16 + S16 + S16 + S16 + S16 + S16 + S16;
    static final String S4096 = S256 + S256 + S256 + S256 + S256 + S256 + S256 + S256
        + S256 + S256 + S256 + S256 + S256 + S256 + S256 + S256;
    static final String BLOCK = S4096 + S4096 + S4096 + S4096 + S4096
        + S4096 + S4096 + S4096 + S4096 + S4096;

    int select(String text) {
        return switch (text) {
            case null -> 0;
            case BLOCK + BLOCK -> 1;
            default -> 2;
        };
    }
}

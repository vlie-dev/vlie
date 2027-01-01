//! tests: J08040 switch-label
//! verdict: javac 27.0.1.1 reject h=feed3629a3484496 compiler.err.limit.string@15:9 compiler.err.limit.string@28:20
// javac compares the selector with each label at the `switch`, so a label too
// long is reported there, once per class.
class Statement {
    static final String S16 = "0123456789abcdef";
    static final String S256 = S16 + S16 + S16 + S16 + S16 + S16 + S16 + S16
        + S16 + S16 + S16 + S16 + S16 + S16 + S16 + S16;
    static final String S4096 = S256 + S256 + S256 + S256 + S256 + S256 + S256 + S256
        + S256 + S256 + S256 + S256 + S256 + S256 + S256 + S256;
    static final String BLOCK = S4096 + S4096 + S4096 + S4096 + S4096
        + S4096 + S4096 + S4096 + S4096 + S4096;

    int select(String text) {
        switch (text) {
//~^ J08040 switch-label
            case "a":
                return 1;
            case BLOCK + BLOCK:
                return 2;
            default:
                return 3;
        }
    }

    static class Rules {
        int select(String text) {
            return switch (text) {
//~^ J08040 switch-label
                case "a" -> 1;
                case "b", BLOCK + BLOCK -> 2;
                default -> 3;
            };
        }
    }
}

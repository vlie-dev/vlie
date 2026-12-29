//! verdict: javac 27.0.1.1 reject h=d3b8fcb89a250169 compiler.err.limit.string@12:38 compiler.err.limit.string@17:38
class ConstantStringTooLongRecovery {
    static final String S16 = "aaaaaaaaaaaaaaaa";
    static final String S256 = S16 + S16 + S16 + S16 + S16 + S16 + S16 + S16
        + S16 + S16 + S16 + S16 + S16 + S16 + S16 + S16;
    static final String S4096 = S256 + S256 + S256 + S256 + S256 + S256 + S256 + S256
        + S256 + S256 + S256 + S256 + S256 + S256 + S256 + S256;
    static final String HALF = S4096 + S4096 + S4096 + S4096
        + S4096 + S4096 + S4096 + S4096 + S4096;

    static class First {
        static final String A = HALF + HALF;
//                              ^ J08040 recovery-continues-analysis
    }

    static class Second {
        static final String B = HALF + HALF;
//                              ^ J08040
    }
}

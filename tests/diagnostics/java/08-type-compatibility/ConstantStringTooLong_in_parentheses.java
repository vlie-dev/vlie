//! tests: J08040 in-parentheses
//! verdict: javac 27.0.1.1 reject h=1affc1474fcb0a1e compiler.err.limit.string@13:20 compiler.err.limit.string@20:20 compiler.err.limit.string@26:33 compiler.err.limit.string@32:15 compiler.err.limit.string@39:24
// BLOCK is 8,192 characters and ten of it are 81,920. javac reports a
// constant in parentheses at the first of them, wherever it is written.
class Parenthesized {
    static final String S16 = "0123456789abcdef";
    static final String S128 = S16 + S16 + S16 + S16 + S16 + S16 + S16 + S16;
    static final String S1024 = S128 + S128 + S128 + S128 + S128 + S128 + S128 + S128;
    static final String BLOCK = S1024 + S1024 + S1024 + S1024 + S1024 + S1024 + S1024 + S1024;

    static class Returned {
        String m() {
            return (BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK);
//~^ J08040 in-parentheses
        }
    }

    static class Twice {
        String m() {
            return ((BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK));
//~^ J08040
        }
    }

    static class ConstantField {
        static final String F = (BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK);
//~^ J08040
    }

    static class Argument {
        void m(Object o) {
            m((BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK));
//~^ J08040
        }
    }

    static class Branch {
        String m(boolean b) {
            return b ? (BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK) : "";
//~^ J08040
        }
    }
}

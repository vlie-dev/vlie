//! tests: J08040 beyond-a-megabyte
//! verdict: javac 27.0.1.1 reject h=d3ec4cd455230673 compiler.err.limit.string@16:218 compiler.err.limit.string@23:29 compiler.err.limit.string@30:228 compiler.err.limit.string@36:234
// BLOCK is 40,960 characters and 26 of it are 1,064,960. javac folds a
// constant of any length and rejects the outermost one a class loads.
class Beyond {
    static final String S16 = "0123456789abcdef";
    static final String S256 = S16 + S16 + S16 + S16 + S16 + S16 + S16 + S16
        + S16 + S16 + S16 + S16 + S16 + S16 + S16 + S16;
    static final String S4096 = S256 + S256 + S256 + S256 + S256 + S256 + S256 + S256
        + S256 + S256 + S256 + S256 + S256 + S256 + S256 + S256;
    static final String BLOCK = S4096 + S4096 + S4096 + S4096 + S4096
        + S4096 + S4096 + S4096 + S4096 + S4096;

    static class Returned {
        String m() {
            return BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK;
//~^ J08040 beyond-a-megabyte
        }
    }

    static class Cast {
        Object m() {
            return (Object) ((String) (BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK));
//~^ J08040
        }
    }

    static class FinalLocal {
        void m() {
            final String s = BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK;
//~^ J08040
        }
    }

    static class NumberAppended {
        String field = BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + 1 + 'c';
//~^ J08040
    }
}

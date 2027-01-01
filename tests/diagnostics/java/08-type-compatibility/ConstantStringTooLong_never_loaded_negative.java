//! tests: J08040 never-loaded
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c90eaa6f03fe63f8
// A comparison of constants is a constant itself, so javac loads its value
// and neither string. It generates no code that a constant keeps from running,
// whatever operators the condition has.
class NeverLoaded {
    static final String S16 = "0123456789abcdef";
    static final String S256 = S16 + S16 + S16 + S16 + S16 + S16 + S16 + S16
        + S16 + S16 + S16 + S16 + S16 + S16 + S16 + S16;
    static final String S4096 = S256 + S256 + S256 + S256 + S256 + S256 + S256 + S256
        + S256 + S256 + S256 + S256 + S256 + S256 + S256 + S256;
    static final String BLOCK = S4096 + S4096 + S4096 + S4096 + S4096
        + S4096 + S4096 + S4096 + S4096 + S4096;
    static final boolean SAME = (BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK)
        == (BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK + BLOCK);

    int compared() {
        if (BLOCK + BLOCK != BLOCK + "x") {
            return 1;
        }
        return 2;
    }

    String branch(String text) {
        if (!SAME) {
            return BLOCK + BLOCK;
        } else if (false && text.isEmpty()) {
            return BLOCK + BLOCK;
        }
        return SAME ? text : BLOCK + BLOCK;
    }

    boolean decided(String text) {
        return false && text.equals(BLOCK + BLOCK)
            || SAME && text.isEmpty();
    }

    String negated(String text) {
        if (!(false && text.isEmpty())) {
        } else {
            return BLOCK + BLOCK;
        }
        return !(true || text.isEmpty()) ? BLOCK + BLOCK : text;
    }

    String nested(String text) {
        if (true && (false && text.isEmpty())) {
            return BLOCK + BLOCK;
        }
        if (text.isEmpty() && (text.isBlank() && false) || !(text.isEmpty() || SAME)) {
            return BLOCK + BLOCK;
        }
        if (text.isEmpty() ? false : !SAME) {
            return BLOCK + BLOCK;
        }
        return text;
    }

    String looped(String text) {
        while (text.isEmpty() && false) {
            text = BLOCK + BLOCK;
        }
        for (; !(text.isEmpty() || true); text = BLOCK + BLOCK) {
            text = BLOCK + BLOCK;
        }
        do {
            if (SAME) {
                break;
            }
            text = BLOCK + BLOCK;
        } while (text.isEmpty());
        assert true : BLOCK + BLOCK;
        return text;
    }

    String left(String text) {
        if (SAME) {
            return text;
        }
        return BLOCK + BLOCK;
    }

    Runnable later() {
        if (!SAME) {
            return () -> System.out.println(BLOCK + BLOCK);
        }
        return null;
    }
}

//! tests: J02010 type-pattern-keyword
//! tests: J02010 final-record-pattern
//! tests: J02010 unnamed-pattern-keyword
//! verdict: javac 27.0.1.1 reject h=492e894fc8ac4988 compiler.err.mod.not.allowed.here@9:36 compiler.err.mod.not.allowed.here@11:45 compiler.err.mod.not.allowed.here@13:47 compiler.err.mod.not.allowed.here@18:29 compiler.err.mod.not.allowed.here@20:37 compiler.err.mod.not.allowed.here@25:40 compiler.err.mod.not.allowed.here@31:18
record Box(Object value) {}

class Patterns {
    boolean typePatterns(Object o) {
        return o instanceof static String s
//~^ J02010 type-pattern-keyword
                || o instanceof Box(private Integer i)
//~^ J02010 type-pattern-keyword
                || o instanceof Box(transient var v);
//~^ J02010 type-pattern-keyword
    }

    boolean recordPatterns(Object o) {
        return o instanceof final Box(var v)
//~^ J02010 final-record-pattern
                || o instanceof Box(final Box(var w));
//~^ J02010 final-record-pattern
    }

    boolean unnamedPatterns(Object o) {
        return o instanceof Box(static _);
//~^ J02010 unnamed-pattern-keyword
    }

    void cases(Object o) {
        switch (o) {
            case final Box(var v) -> {}
//~^ J02010 final-record-pattern
            default -> {}
        }
    }
}

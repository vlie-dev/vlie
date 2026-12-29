//! tests: J02008 repeated-on-pattern
//! verdict: javac 27.0.1.1 reject h=6af64744109c37b6 compiler.err.repeated.modifier@7:35 compiler.err.repeated.modifier@9:43 compiler.err.repeated.modifier@11:43
record Box(Object value) {}

class Patterns {
    boolean repeated(Object o) {
        return o instanceof final final String s
//~^ J02008 repeated-on-pattern
                || o instanceof Box(final final var v)
//~^ J02008 repeated-on-pattern
                || o instanceof Box(final final _);
//~^ J02008 repeated-on-pattern
    }
}

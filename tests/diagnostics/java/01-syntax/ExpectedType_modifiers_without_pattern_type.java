//! tests: J01007 modifiers-without-pattern-type
//! verdict: javac 27.0.1.1 reject h=260cf9db76577dc8 compiler.err.illegal.start.of.type@9:40 compiler.err.illegal.start.of.type@14:38 compiler.err.illegal.start.of.expr@20:29 compiler.err.illegal.start.of.type@28:28
record Box(Object value) {}

@interface Marker {}

class Patterns {
    boolean annotated(Object o) {
        return o instanceof Box(@Marker);
//~^ J01007 modifiers-without-pattern-type
    }

    boolean modified(Object o) {
        return o instanceof Box(final);
//~^ J01007 modifiers-without-pattern-type
    }

    void annotatedCaseLabel(Object o) {
        switch (o) {
            case Box(@Marker) -> {}
//~^ J01007 modifiers-without-pattern-type
            default -> {}
        }
    }

    void modifiedCaseLabel(Object o) {
        switch (o) {
            case Pair(final, var y) -> {}
//~^ J01007 modifiers-without-pattern-type
            default -> {}
        }
    }
}

record Pair(Object first, Object second) {}

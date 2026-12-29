//! tests: J01007 annotated-pattern-variables
//! tests: J01007 modified-unnamed-patterns
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ffef057bdce52809
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.LOCAL_VARIABLE)
@interface OnLocal {}

@Target(ElementType.TYPE_USE)
@interface OnUse {}

record Pair(Object first, Object second) {}

record Box(Object value) {}

class Patterns {
    void cases(Object o) {
        switch (o) {
            case Pair(@OnLocal Integer a, @OnLocal var b) -> {}
            case Box(@OnLocal CharSequence s) when s.isEmpty() -> {}
            case Box(@OnLocal final String s) -> {}
            case Box(final @OnLocal Long n) -> {}
            case Box(Box(@OnLocal int[] values)) -> {}
            case @OnLocal final Double d -> {}
            default -> {}
        }
    }

    boolean tests(Object o) {
        return o instanceof @OnLocal String s
                || o instanceof final @OnLocal Integer i
                || o instanceof Pair(@OnLocal var x, @OnLocal final var y)
                || o instanceof Box(@OnLocal final @OnUse String t)
                || o instanceof Box(@OnLocal java.lang.Long n)
                || o instanceof Box(@OnLocal() Short sh)
                || o instanceof @OnUse Character;
    }

    void unnamed(Object o) {
        if (o instanceof Pair(@OnLocal _, final _)) {}
        if (o instanceof Box(@OnLocal var _)) {}
        switch (o) {
            case Box(@OnLocal _) -> {}
            case final _ -> {}
        }
    }
}

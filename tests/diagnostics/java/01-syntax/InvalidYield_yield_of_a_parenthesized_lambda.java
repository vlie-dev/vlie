//! tests: J01104 yield-of-a-parenthesized-lambda
//! expect: none
//! verdict: javac 27.0.1.1 accept h=048fc8893bd16c00
// `yield (a, b) -> ..` yields a lambda: javac's parser reads a `->` after the
// parentheses' matching `)` as a lambda, though a comma inside would
// otherwise make them a call's arguments, and so does `yield () -> ..` with
// empty parentheses (REQ-6873). error-prone's `BugChecker` is the shape.
import java.util.function.BiPredicate;
import java.util.function.Supplier;

class Pick {
    static BiPredicate<String, Integer> pick(int n) {
        return switch (n) {
            case 0 -> (a, b) -> false;
            default -> {
                yield (a, b) -> a.length() == b;
            }
        };
    }

    static Supplier<String> supply(int n) {
        return switch (n) {
            default -> {
                yield () -> "x";
            }
        };
    }
}

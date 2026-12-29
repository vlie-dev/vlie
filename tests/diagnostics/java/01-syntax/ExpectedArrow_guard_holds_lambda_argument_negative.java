//! tests: J01010 guard-holds-lambda-argument
//! expect: none
//! verdict: javac 27.0.1.1 accept h=035253b19cf5250c
// A `when` guard may pass a lambda as a method argument, where its `->`
// can't be the switch arrow, in either parameter form.
import java.util.List;

class C {
    int bare(Object o, List<Integer> xs) {
        return switch (o) {
            case String t when xs.stream().anyMatch(x -> x > 0) -> 0;
            default -> 1;
        };
    }

    int parenthesized(Object o, List<Integer> xs) {
        return switch (o) {
            case String t when xs.stream().anyMatch((x) -> x > 0) -> 0;
            default -> 1;
        };
    }
}

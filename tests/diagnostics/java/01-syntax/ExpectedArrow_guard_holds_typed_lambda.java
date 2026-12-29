//! tests: J01010 guard-holds-typed-lambda
//! expect: none
//! verdict: javac 27.0.1.1 accept h=81ec6a7ad1c6fa76
// A `when` guard reads `() -> …` and a lambda that declares its parameter
// types as a lambda at any level, a cast operand included, because neither
// can be a parenthesized expression before the switch arrow, including a
// parameter type whose arguments carry wildcards, nesting or annotations.
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.util.List;
import java.util.Map;
import java.util.function.BiPredicate;
import java.util.function.Predicate;
import java.util.function.Supplier;

@Target(ElementType.TYPE_USE)
@interface A {}

class C {
    int emptyInCast(Object o) {
        return switch (o) {
            case String t when ((Supplier<Boolean>) () -> true).get() -> 0;
            default -> 1;
        };
    }

    int emptyWithBlockBody(Object o) {
        return switch (o) {
            case String t when ((Supplier<Boolean>) () -> { return true; }).get() -> 0;
            default -> 1;
        };
    }

    int emptyInConditional(Object o, boolean b) {
        return switch (o) {
            case String t when b ? ((Supplier<Boolean>) () -> true).get() : false -> 0;
            default -> 1;
        };
    }

    int emptyInParenthesizedConditional(Object o, boolean b) {
        return switch (o) {
            case String t when (b ? (Supplier<Boolean>) () -> true : null) != null -> 0;
            default -> 1;
        };
    }

    int typedParameter(Object o) {
        return switch (o) {
            case String t when ((Predicate<String>) (String x) -> true).test(t) -> 0;
            default -> 1;
        };
    }

    int genericParameter(Object o) {
        return switch (o) {
            case String t when ((Predicate<List<? extends Number>>) (List<? extends Number> l) -> l.isEmpty()).test(List.of()) -> 0;
            case Integer t when ((Predicate<Map.Entry<String, Integer>>) (Map.Entry<String, Integer> e) -> true).test(null) -> 1;
            case Long t when ((Predicate<List<@A String>>) (List<@A String> l) -> true).test(null) -> 2;
            default -> 3;
        };
    }

    int varParameter(Object o) {
        return switch (o) {
            case String t when ((Predicate<String>) (var x) -> true).test(t) -> 0;
            default -> 1;
        };
    }

    int finalAnnotatedParameters(Object o) {
        return switch (o) {
            case String t when ((BiPredicate<String, String[]>) (final String x, @Deprecated String[] ys) -> true).test(t, new String[0]) -> 0;
            default -> 1;
        };
    }

    int nestedEmpty(Object o) {
        return switch (o) {
            case String t when ((Supplier<Supplier<Boolean>>) () -> () -> true).get().get() -> 0;
            default -> 1;
        };
    }

    int colonCase(Object o) {
        switch (o) {
            case String t when ((Supplier<Boolean>) () -> true).get():
                return 0;
            default:
                return 1;
        }
    }
}

//! tests: J01010 guard-holds-lambda-in-nested-body
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f92c4b98e6cf0811
// A `when` guard reads `x -> …` and `(x) -> …` as a lambda inside an array
// initializer, an anonymous class body, a lambda body or a nested switch
// body, because the switch arrow can't come before that construct closes.
import java.util.List;
import java.util.function.Consumer;
import java.util.function.Predicate;
import java.util.function.Supplier;

class C {
    int emptyInArrayInitializer(Object o) {
        return switch (o) {
            case Double t when new Runnable[] { () -> {} }.length > 0 -> 0;
            default -> 1;
        };
    }

    int bareInArrayInitializer(Object o) {
        return switch (o) {
            case String t when new Object[] { (Predicate<String>) x -> true, (Predicate<String>) (x) -> true }.length > 0 -> 0;
            default -> 1;
        };
    }

    int fieldOfAnonymousClass(Object o) {
        return switch (o) {
            case String t when new Object() { Runnable r = () -> {}; Consumer<String> c = x -> {}; }.hashCode() > 0 -> 0;
            default -> 1;
        };
    }

    int methodOfAnonymousClass(Object o) {
        return switch (o) {
            case String t when new Object() { boolean f() { Predicate<String> p = (x) -> true; return p.test(""); } }.f() -> 0;
            default -> 1;
        };
    }

    int lambdaBody(Object o) {
        return switch (o) {
            case String t when ((Supplier<Predicate<String>>) () -> x -> true).get().test(t) -> 0;
            default -> 1;
        };
    }

    int nestedSwitchRule(Object o) {
        return switch (o) {
            case String t when switch (t) {
                case "a" -> ((Predicate<String>) x -> true).test(t);
                case "b" -> { Supplier<Boolean> s = () -> true; yield s.get(); }
                default -> List.of(1).stream().anyMatch(x -> true);
            } -> 0;
            default -> 1;
        };
    }

    int colonCase(Object o) {
        switch (o) {
            case Double t when new Runnable[] { () -> {} }.length > 0:
                return 0;
            default:
                return 1;
        }
    }
}

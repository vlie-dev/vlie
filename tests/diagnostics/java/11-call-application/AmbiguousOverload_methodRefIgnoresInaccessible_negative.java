//! tests: J11006 method-ref-ignores-inaccessible-overload
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cb237b183d883018
import java.util.function.Function;
class Box<T> {
    private static <T> Box<T> ofAll(int[] hidden) { return null; }
    public static <T> Box<T> ofAll(Iterable<? extends T> items) { return null; }
}
class Holder {
    <T> Function<Iterable<T>, Box<T>> mapper() {
        return Box::ofAll;
    }
}

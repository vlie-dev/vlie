//! expect: none
//! verdict: javac 27.0.1.1 accept h=f79eb41222938585
// ===== file: Try.java =====
import java.util.function.Function;

interface Try<T> {
    T get();

    default <X extends Throwable> T getOrElseThrow(Function<? super Throwable, X> provider) throws X {
        return get();
    }

    static <T> Try<T> success(T value) {
        return () -> value;
    }
}
// ===== file: Use.java =====
// A type variable that appears only in a method's `throws` clause and is
// bounded only by the lambda's `null` result is inferred as
// `RuntimeException` (JLS 18.1.3, 18.4), so the call throws no checked
// exception, whether its result is used alone or as another call's argument.
import java.util.Objects;

class Use {
    void m() {
        String a = Try.success("a").getOrElseThrow(x -> null);
        Objects.equals(Try.success("a").getOrElseThrow(x -> null), "a");
    }
}

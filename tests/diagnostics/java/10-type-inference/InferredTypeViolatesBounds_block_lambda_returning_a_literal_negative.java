//! tests: J10003 block-lambda-returning-a-literal-solves-its-result
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5a1ecd6ea4ccc45a
import java.util.function.Supplier;

class Lazy<T> {
    static <T extends Number> Lazy<T> of(Supplier<? extends T> supplier) { return new Lazy<>(); }

    static <L, R> Lazy<R> cond(boolean test, Supplier<? extends R> right, Supplier<? extends L> left) {
        return new Lazy<>();
    }

    static void use() {
        Lazy<Integer> number = Lazy.of(() -> {
            System.out.println("computing");
            return 21;
        });
        Lazy<Integer> chosen = Lazy.cond(false, () -> { return 1; }, () -> "left");
    }
}

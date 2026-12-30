//! tests: J08010 declarations-found
//! expect: none
//! verdict: javac 27.0.1.1 accept h=617f54556391e72f
import java.util.function.BiFunction;
import java.util.function.Consumer;
import java.util.function.Function;
import java.util.function.IntFunction;
import java.util.function.Supplier;

class References implements Cloneable {
    static void log(Object o) { }

    static void format(String pattern, Object... args) { }

    void run() { }

    Object copy() throws CloneNotSupportedException {
        Supplier<Object> self = this::toString;
        return self.get();
    }

    void check() {
        Consumer<String> widened = References::log;
        Consumer<String> varargs = References::format;
        Consumer<Object> printer = System.out::println;
        Function<String, Integer> length = String::length;
        BiFunction<String, String, Boolean> equal = String::equals;
        IntFunction<String[]> arrays = String[]::new;
        Runnable bound = this::run;
        Consumer<References> unbound = References::run;
    }
}

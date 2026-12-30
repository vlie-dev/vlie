//! tests: J11012 resolved-references
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3589ac9aac65261c
import java.util.function.Supplier;

class References<X> {
    static class Box<T> {
        <U> Box() { }
    }

    static void stop() { }

    void run() { }

    void check() {
        Runnable plain = References::stop;
        Runnable inherited = this::run;
        Supplier<String> object = this::toString;
        Supplier<Box<String>> diamond = Box<String>::new;
        Supplier<Box<String>> explicit = Box<String>::<Number>new;
    }
}

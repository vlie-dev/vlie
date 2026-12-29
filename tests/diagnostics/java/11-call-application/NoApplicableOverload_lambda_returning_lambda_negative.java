//! tests: J11002 lambda-returning-lambda
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e82127e01772d2b4
import java.util.List;
import java.util.function.Function;
import java.util.stream.Stream;

@FunctionalInterface
interface Executable {
    void execute() throws Throwable;
}

class Assertions {
    static void assertAll(Executable... executables) {}

    static void assertAll(Stream<Executable> executables) {}

    static void assertAll(String heading, Stream<Executable> executables) {}

    static <R> Stream<R> map(List<String> names, Function<String, R> f) {
        return null;
    }
}

class Use {
    static void check(String name) {}

    void m(List<String> names) {
        Stream<Executable> standalone = names.stream().map(name -> () -> check(name));
        Assertions.assertAll(names.stream().map(name -> () -> check(name)));
        Assertions.assertAll(names.stream().map(name -> () -> {
            check(name);
        }));
        Assertions.assertAll(Assertions.map(names, name -> () -> check(name)));
        Assertions.assertAll("heading", names.stream().map(name -> Use::run));
    }

    static void run() {}
}

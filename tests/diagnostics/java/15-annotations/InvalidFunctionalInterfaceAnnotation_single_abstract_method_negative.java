//! tests: J15011 one-abstract-method
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6266f65fdff67163
import java.util.function.Function;

@FunctionalInterface
interface Single {
    void run();

    default void twice() {
        run();
        run();
    }

    static Single noop() { return () -> {}; }

    boolean equals(Object other);

    String toString();
}

@FunctionalInterface
interface Inherited extends Function<String, Integer> {}

interface Base {
    void act();
}

@FunctionalInterface
interface Narrowed extends Base {
    void act();
}

//! tests: J13026 library-type-argument
//! verdict: javac 27.0.1.1 reject h=f81e6ea21697dc65 compiler.err.types.incompatible(compiler.misc.incompatible.abstract.default,-)@9:10
import java.util.function.Consumer;

interface Greeter {
    default void accept(String name) {}
}

abstract class Greeting implements Consumer<String>, Greeter {}
//~^ J13026 library-type-argument

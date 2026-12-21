//! tests: J13010 library-type-argument
//! verdict: javac 25.0.5 reject h=dff7b1ed06bcca56 compiler.err.types.incompatible(compiler.misc.incompatible.abstract.default,-)@9:10
import java.util.function.Consumer;

interface Greeter {
    default void accept(String name) {}
}

abstract class Greeting implements Consumer<String>, Greeter {}
//~^ J13010 library-type-argument

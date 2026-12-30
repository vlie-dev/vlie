//! tests: J11001 erroneous-argument
//! verdict: javac 27.0.1.1 reject h=b44217ee869705b7 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@24:19 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@26:17 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@28:14 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@30:15 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@32:20 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@34:19 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@36:19
// An argument with an error of its own leaves the call unreported, whatever
// makes its method fail: the count, another argument, a lambda's parameters,
// or a class with only its default constructor.
import java.util.List;
import java.util.function.Function;

class InvalidArgumentCount_erroneous_argument_negative {
    static class Empty {}

    static class Box<T> {
        Box(T value) {}
    }

    void take(int count) {}

    void pair(int count, int price) {}

    void apply(int count, Function<String, String> f) {}

    <T> void generic(T value) {}

    void run(List<Missing> unknown) {
//                ^ J06007
        take(1, missing);
//              ^ J06004
        pair(missing, "text");
//           ^ J06004
        apply(missing, () -> "text");
//            ^ J06004
        generic(1, missing);
//                 ^ J06004
        new Empty(missing);
//                ^ J06004
        new Box<>(missing, 1);
//                ^ J06004
        take(1, unknown);
    }
}

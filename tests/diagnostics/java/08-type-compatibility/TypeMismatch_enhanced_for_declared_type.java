//! verdict: javac 27.0.1.1 reject h=8bc64de7551684ce compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@6:25
import java.util.List;

class Loops {
    static void check(List<Object> objects, List<? extends Number> numbers, Iterable<int[]> arrays) {
        for (String s : objects) {}
                     // ^^^^^^^ J08001 enhanced-for-declared-type
        for (Number n : numbers) {}
        for (var v : numbers) {}
        for (int[] a : arrays) {}
        for (final long l : List.of(1, 2)) {}
    }
}

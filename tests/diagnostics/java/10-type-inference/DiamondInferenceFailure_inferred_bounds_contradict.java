//! verdict: javac 27.0.1.1 reject h=073d7f6eac957f9d compiler.err.cant.apply.diamond.1(compiler.misc.diamond,-)@16:25 compiler.err.cant.apply.diamond.1(compiler.misc.diamond,-)@18:21
import java.util.List;

class Boxes {
    static class Numbered<T extends Number> {
        Numbered(T value) {
        }
    }

    static class Same<T> {
        Same(List<T> first, List<T> second) {
        }
    }

    void make(List<Integer> ints, List<String> strings) {
        Numbered<?> n = new Numbered<>("");
        //~^ J10001 inferred-bounds-contradict
        Same<?> s = new Same<>(ints, strings);
        //~^ J10001 inferred-bounds-contradict
    }
}

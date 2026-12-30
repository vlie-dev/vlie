//! tests: J08001 primitive-array-constructor-reference
//! expect: none
//! verdict: javac 27.0.1.1 accept h=215edbce531dc381
// An array constructor reference to an array of primitive arrays is the
// function `int -> double[][]` (JLS 15.13), which a generic method's
// `IntFunction<A[]>` parameter meets with `A` the primitive array type.
import java.util.List;
import java.util.function.IntFunction;

class PrimitiveArrayReferences {
    static <A> A[] make(IntFunction<A[]> generator) {
        return generator.apply(0);
    }

    double[][] run(List<String> source, List<String> target) {
        double[][] costs = source.stream()
            .map(s -> target.stream().mapToDouble(t -> 1.0).toArray())
            .toArray(double[][]::new);
        int[][] ints = source.stream().map(s -> new int[0]).toArray(int[][]::new);
        double[][] made = make(double[][]::new);
        IntFunction<int[]> plain = int[]::new;
        Object cast = (IntFunction<long[]>) long[]::new;
        return costs;
    }
}

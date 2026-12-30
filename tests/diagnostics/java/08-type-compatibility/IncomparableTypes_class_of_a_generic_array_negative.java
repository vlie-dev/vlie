//! tests: J08005 class-of-a-generic-array
//! expect: none
//! verdict: javac 27.0.1.1 accept h=38aa02b4ef6220a0
// `getClass()` is typed `Class<? extends |T|>` for a receiver of type `T`
// (JLS 4.3.2), and the erasure of an array is the array of its element's
// erasure (JLS 4.6), so an `E[]` gives `Class<? extends Object[]>`.
import java.util.List;

class ArrayClass {
    static <T> boolean probe(T[] a) {
        return a.getClass() == Object[].class;
    }

    static <T extends Number> boolean bounded(T[] a) {
        return a.getClass() == Integer[].class;
    }

    static <T> boolean nested(T[][] a) {
        return a.getClass() != String[][].class;
    }

    static boolean parameterized(List<String>[] a) {
        return a.getClass() == List[].class;
    }

    static boolean primitives(int[] a) {
        return a.getClass() == int[].class;
    }

    static <T> Class<? extends Object[]> assigned(T[] a) {
        return a.getClass();
    }
}

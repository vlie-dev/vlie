//! expect: none
//! verdict: javac 27.0.1.1 accept h=a504f4a835b524a6
import java.util.function.Function;
import java.util.function.Supplier;

public class MethodReferenceDeclarationAndEnclosingProjection {
    public static class Outer<E> {
        public class Inner {
            public Inner(E value) {}
            public E take(E value) { return value; }
        }
        public Inner make(E value) { return new Inner(value); }
    }

    public static class Mismatched {
        public int zeroInst() { return 1; }
        public int op(Mismatched self) { return 2; }
        public static int op() { return 3; }
    }

    interface StrFn { Object apply(String s); }
    interface IntFn { Object apply(Integer i); }

    static String pick(StrFn f) { return ""; }
    static int pick(IntFn f) { return 0; }

    static String pickZeroOrCons(Supplier<Integer> r) { return ""; }
    static int pickZeroOrCons(Function<Mismatched, Integer> c) { return 0; }

    void validEnclosingProjectionAndDeclarationSearch(Outer<String> outer, Outer<String>.Inner inner) {
        String s1 = pick(outer::make);
        String s2 = pick(inner::take);
        int i1 = pickZeroOrCons(Mismatched::zeroInst);
        String s3 = pickZeroOrCons(Mismatched::op);
        Object keep = s1 + s2 + s3 + i1;
    }
}

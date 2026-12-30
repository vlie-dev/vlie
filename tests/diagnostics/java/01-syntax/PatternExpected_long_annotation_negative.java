//! expect: none
//! tests: J01008 missing-operand
//! verdict: javac 27.0.1.1 accept h=34670588c52371b4
// Lookahead has no length limit: what follows a long annotation, lambda
// parameter list or type argument list is still read as what it is.
import java.util.function.Function;

class LongLookahead {
    @interface Numbers {
        int[] value();
    }

    record Box(Object value) {}

    int lambda(Object x) {
        Function<Integer, Integer> f = (@Numbers({1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1}) Integer y) -> y;
        return f.apply(1);
    }

    boolean pattern(Object x) {
        return x instanceof @Numbers({1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1}) String y && y.isEmpty();
    }

    void loop(int[][] rows) {
        for (@Numbers({1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1}) int[] row : rows) {
            Object z = row;
        }
    }
}

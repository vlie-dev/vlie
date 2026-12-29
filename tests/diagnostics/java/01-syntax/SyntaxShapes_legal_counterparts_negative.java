//! tests: J01077 declaration-in-a-block-body
//! tests: J01078 initializer-without-size
//! tests: J01079 size-without-initializer
//! tests: J01080 wildcard-array-creation
//! tests: J01081 case-null-default
//! tests: J01082 guard-after-a-pattern
//! tests: J01083 semicolon-after-a-type
//! tests: J01084 brackets-before-the-ellipsis
//! tests: J01085 brackets-after-the-component-type
//! tests: J01086 plain-receiver
//! tests: J01087 var-as-a-local-type
//! tests: J01088 unannotated-class-literal
//! tests: J01089 primitive-class-literal
//! tests: J01090 creation-with-arguments
//! tests: J01091 sizes-from-the-first-dimension
//! tests: J01092 qualified-call-with-type-arguments
//! tests: J01093 non-sealed-as-one-keyword
//! tests: J01094 unnamed-local-with-initializer
//! tests: J01097 receiver-of-the-declaring-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=34d8915ab33b762d
import java.util.List;

sealed interface Shape permits Square {}

non-sealed class Square implements Shape {}
;

record Samples(int[] values) {}

class Shapes {
    <T> T id(T value) { return value; }

    void receiver(Shapes this) {}

    void varargs(int[]... rows) {}

    Object values(boolean flag, Object o) {
        if (flag) {
            int count = 1;
        }
        int[] a = new int[] {1, 2};
        int[] b = new int[2];
        List<?>[] c = new List<?>[2];
        int[][] grid = new int[2][];
        var d = 1;
        int _ = 1;
        Object type = String.class;
        Object prim = int.class;
        Object made = new Object();
        String s = this.<String>id("a");
        switch (o) {
            case Integer i when i > 0 -> {}
            case null, default -> {}
        }
        return grid;
    }
}

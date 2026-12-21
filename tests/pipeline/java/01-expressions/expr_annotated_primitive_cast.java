import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

class AnnotatedPrimitiveCast {
    void m(Object o, double d) {
        int x = (@NonNull int) d;
        int[] a = (int @A []) o;
        long[][] b = (long @A [] @B []) o;
    }
}

@Target(ElementType.TYPE_USE) @interface NonNull {}
@Target(ElementType.TYPE_USE) @interface A {}
@Target(ElementType.TYPE_USE) @interface B {}

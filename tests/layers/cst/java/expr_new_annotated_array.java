import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

class NewAnnotatedArray {
    Object[] a = new @NonNull Object @A [2] @B [3];
    int[] b = new int @C [10];
}

@Target(ElementType.TYPE_USE) @interface NonNull {}
@Target(ElementType.TYPE_USE) @interface A {}
@Target(ElementType.TYPE_USE) @interface B {}
@Target(ElementType.TYPE_USE) @interface C {}

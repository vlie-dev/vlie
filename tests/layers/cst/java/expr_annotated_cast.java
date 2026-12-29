import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

class AnnotatedCast {
    void m(Object o) {
        String s = (@NonNull String) o;
        Object x = (@A @B(1) String) o;
    }
}

@Target(ElementType.TYPE_USE) @interface NonNull {}
@Target(ElementType.TYPE_USE) @interface A {}
@Target(ElementType.TYPE_USE) @interface B { int value(); }

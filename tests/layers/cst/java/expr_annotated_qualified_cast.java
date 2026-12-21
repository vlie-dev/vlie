import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

class AnnotatedQualifiedCast {
    static class Outer {
        static class Inner {}
    }

    void m(Object o) {
        Object x = (Outer. @A Inner) o;
        Object y = (java. @TA lang. @TB Object) o;
    }
}

@Target(ElementType.TYPE_USE) @interface A {}
@Target(ElementType.TYPE_USE) @interface TA {}
@Target(ElementType.TYPE_USE) @interface TB {}

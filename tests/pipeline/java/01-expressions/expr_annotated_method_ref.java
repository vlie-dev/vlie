import java.lang.annotation.*;
class AnnotatedMethodRef {
    @Target(ElementType.TYPE_USE)
    @interface A {}

    static void test() {
        Runnable r1 = @A String::new;
        Runnable r2 = @A AnnotatedMethodRef::test;
    }
}

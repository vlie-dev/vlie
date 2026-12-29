import java.lang.annotation.*;

class QualifiedAnnotatedLocal {
    @Target(ElementType.TYPE_USE)
    @interface NonNull {}

    static class Outer {
        class Inner {}
    }

    void test() {
        Outer.@NonNull Inner x = null;
    }
}

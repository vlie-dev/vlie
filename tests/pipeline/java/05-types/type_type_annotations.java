import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.util.List;

class C {
    class TypeAnnotations {
    List<@NonNull String> list;
    List<? extends @Readonly Object> wildcardList;
    @Foo(1) String @Foo(2)[] @Foo(3)[] arrayField;
}

    @Target(ElementType.TYPE_USE)
    @interface NonNull {}

    @Target(ElementType.TYPE_USE)
    @interface Readonly {}

    @Target(ElementType.TYPE_USE)
    @interface Foo {
        int value();
    }
}

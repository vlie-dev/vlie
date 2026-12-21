class VarargsAnnotation {
    void method(Object @NonNull... args) {}
    void multi(String @A @B... values) {}
}

@java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)
@interface NonNull {}

@java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)
@interface A {}

@java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)
@interface B {}

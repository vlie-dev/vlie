class AnnotatedNewArray {
    Object sized() {
        return new @A String @B(1) [1] @B(2) [2];
    }

    Object initialized() {
        return new @A String @B(3) [] @B(4) [] { };
    }
}

@java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)
@interface A { }
@java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)
@interface B { int value(); }

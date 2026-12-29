class AnnotatedExtraDims {
    String field @A [];
    String[] method() @B [] { return null; }
    void params(int x @C [], String y @D [] @E []) {}
}

@java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)
@interface A {}

@java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)
@interface B {}

@java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)
@interface C {}

@java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)
@interface D {}

@java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)
@interface E {}

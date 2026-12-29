//! expect: none
//! tests: J08001 method-variable-bounded-by-class-variable
//! verdict: javac 27.0.1.1 accept h=3c8843fab48dcc7a
// Near miss: under JLS 18.4 and 5.1.10, `java_glb` must keep nested type
// variables rigid (`E` inside `Box<E>`), so `glb(Box<?>, Box<E>)` resolves
// to `Box<E>` rather than dropping it in favor of `Box<?>`.
class GlbNestedTypeVariableOk<E extends CharSequence> {
    static class Box<X extends CharSequence> implements AutoCloseable {
        @Override
        public void close() {}
    }

    @SuppressWarnings("unchecked")
    private <T extends Box<?>> T openBox() {
        return null;
    }

    void use() {
        Box<E> b1 = openBox();
        try (Box<E> b2 = openBox()) {
            Box<E> b3 = b2;
        }
    }
}

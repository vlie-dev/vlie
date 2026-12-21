//! tests: J09005 local-class-shadows-outer-non-generic
//! expect: none
//! verdict: javac 25.0.5 accept h=7d7af5a758c45920
class LocalShadowsOuter {
    static class SomeClass {}
    void test() {
        abstract class SomeClass<T extends SomeClass<T>> {
            abstract T self();
        }
        SomeClass<?> ref = null;
        if (ref == null) {}
    }
}

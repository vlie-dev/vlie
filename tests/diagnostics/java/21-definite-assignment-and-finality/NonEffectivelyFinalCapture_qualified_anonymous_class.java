//! verdict: javac 27.0.1.1 reject h=20ecdd9549bd15d1 compiler.err.cant.ref.non.effectively.final.var(compiler.misc.inner.cls,-)@14:17
class Generic<T> {
    class Nested {
        int anotherVar = 2;
    }
}

class Use {
    void test() {
        int captured = 1;
        Generic<Integer> outer = new Generic<>();
        Generic<Integer>.Nested a = outer.new Nested() {
            void method() {
                captured += anotherVar;
//              ^ J21007 qualified-anonymous-class-assigns-outer-local
            }
        };
    }
}

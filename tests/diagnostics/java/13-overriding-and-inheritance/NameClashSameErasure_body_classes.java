//! verdict: javac 27.0.1.1 reject h=90c9cb430e982056 compiler.err.name.clash.same.erasure@10:18 compiler.err.name.clash.same.erasure@15:18 compiler.err.name.clash.same.erasure@22:14 compiler.err.name.clash.same.erasure@27:14
// A body-local class, anonymous class, enum or record has ordinary
// Java declarations with erased method signatures.
class Box<T> {} class A {} class B {}
class C {
    void use() {
        class Local {
            int field;
            void f(Box<A> a) {}
            void f(Box<B> b) {}
//~^ J13009 same-erasure-body-class
        }
        Object o = new Object() {
            void f(Box<A> a) {}
            void f(Box<B> b) {}
//~^ J13009 same-erasure-body-class
        };
    }
    enum E {
        ONE;
        void f(Box<A> a) {}
        void f(Box<B> b) {}
//~^ J13009 same-erasure-body-class
    }
    record R(int value) {
        void f(Box<A> a) {}
        void f(Box<B> b) {}
//~^ J13009 same-erasure-body-class
    }
}

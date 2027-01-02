//! verdict: javac 27.0.1.1 reject h=835137bf977530e1 compiler.err.already.defined(-,kindname.method)@7:10 compiler.err.already.defined(-,kindname.method)@10:46 compiler.err.already.defined(-,kindname.method)@13:10 compiler.err.array.and.varargs@16:10 compiler.err.already.defined(-,kindname.constructor)@19:5 compiler.err.already.defined(-,kindname.constructor)@24:13 compiler.err.already.defined(-,kindname.method)@27:18 compiler.err.already.defined(-,kindname.method)@32:18
// Resolved types determine method identity even with different spellings.
class Box<T> {}
class C {
    static class Item {}
    void f(Item a) {}
    void f(C.Item b) {}
//~^ J05007 duplicate-resolved-type
    <T extends Comparable<T>> void h(T a) {}
    <U extends java.lang.Comparable<U>> void h(U b) {}
//~^ J05007 duplicate-resolved-bound
    void w(Box<?> a) {}
    void w(Box<? extends Object> b) {}
//~^ J05007 duplicate-resolved-wildcard
    void q(String... a) {}
    void q(java.lang.String[] b) {}
//~^ J05012 duplicate-resolved-varargs
    C(String a) {}
    C(java.lang.String b) {}
//~^ J05007 duplicate-resolved-constructor
    void local() {
        class Local {
            Local(String a) {}
            Local(java.lang.String b) {}
//~^ J05007 duplicate-local-constructor
            void f(String a) {}
            void f(java.lang.String b) {}
//~^ J05007 duplicate-local-method
        }
        Object o = new Object() {
            void f(String a) {}
            void f(java.lang.String b) {}
//~^ J05007 duplicate-anonymous-method
        };
    }
}

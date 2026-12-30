//! verdict: javac 27.0.1.1 reject h=3eb14522ad8b71f2 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@23:26 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@24:26 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@32:19 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@33:19 compiler.err.prob.found.req(compiler.misc.incompatible.type.in.conditional,-)@37:36 compiler.err.prob.found.req(compiler.misc.incompatible.type.in.conditional,-)@38:32
// Common supertype of distinct generic branches is order-independent and
// merges shared ancestor type arguments rather than picking one branch's.
class ConditionalCommonSupertypeCommutative {
    interface Animal {}
    static class Dog implements Animal {}
    static class Cat implements Animal {}
    interface Seq<T> {}
    interface Bag<T> extends Seq<T> {}
    interface Marker {}
    static class Queue<T> implements Bag<T>, Marker {}
    static class List<T> implements Bag<T>, Marker {}

    void ok(boolean flag, Queue<Dog> q, List<Cat> l) {
        var ab = flag ? q : l;
        var ba = flag ? l : q;
        Bag<? extends Animal> a = ab;
        Bag<? extends Animal> b = ba;
        Seq<? extends Animal> c = ab;
        Seq<? extends Animal> d = ba;
        Marker m1 = ab;
        Marker m2 = ba;
        Bag<Dog> badAb = ab; //~ J08001
        Bag<Dog> badBa = ba; //~ J08001
    }

    <T extends Animal> void rigidBound(boolean flag, T t, Dog dog) {
        var ab = flag ? t : dog;
        var ba = flag ? dog : t;
        Animal a = ab;
        Animal b = ba;
        T badT1 = ab; //~ J08001
        T badT2 = ba; //~ J08001
    }

    void mismatch(boolean flag, Queue<Dog> q, List<Cat> l) {
        Bag<Dog> bad1 = flag ? q : l; //~ J08001
        Bag<Dog> bad2 = flag ? l : q; //~ J08001
    }
}

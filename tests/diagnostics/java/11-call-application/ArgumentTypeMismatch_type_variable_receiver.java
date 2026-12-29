//! tests: J11003 type-variable-receiver
//! verdict: javac 27.0.1.1 reject h=43e782403718f6ad compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@16:17 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@21:15 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@23:17 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@28:15
// A receiver typed by a type variable has the members of its bound (JLS
// 4.4), each component of an intersection bound included (JLS 4.9), so a
// parameter takes its type from the bound: `String` through `Box<String>`,
// and the erasure `CharSequence` through a raw `Box` (JLS 4.8).
class Box<T extends CharSequence> {
    <U extends T> void put(U u) {}

    void plain(T t) {}
}

@SuppressWarnings({"rawtypes", "unchecked"})
class Use {
    <B extends Box<String>> void parameterized(B b) {
        b.plain(1);
        //      ^ J11003 type-variable-receiver
    }

    <B extends Box> void raw(B b) {
        b.put(1);
        //    ^ J11003 type-variable-receiver
        b.plain(2);
        //      ^ J11003 type-variable-receiver
    }

    <B extends Box & Runnable> void intersection(B b) {
        b.put(1);
        //    ^ J11003 type-variable-receiver
    }
}

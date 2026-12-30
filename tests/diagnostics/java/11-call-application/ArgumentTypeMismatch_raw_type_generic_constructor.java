//! tests: J11003 raw-type-generic-constructor
//! verdict: javac 27.0.1.1 reject h=573bec585b8e6f0b compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@20:25 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@22:27
// A raw creation calls the erasure of a generic constructor (JLS 4.8):
// `<U extends T>` erases to `CharSequence`, the erasure of `T`'s bound, and
// `<U extends CharSequence>` to `CharSequence`, which an `int` doesn't
// convert to.
class Box<T extends CharSequence> {
    <U extends T> Box(U u) {}
}

class Pair<T extends CharSequence> {
    Pair(T t) {}

    <U extends CharSequence> Pair(U u, int x) {}
}

@SuppressWarnings({"rawtypes", "unchecked"})
class Use {
    void f() {
        Box a = new Box(1);
        //              ^ J11003 raw-type-generic-constructor
        Pair b = new Pair(1, 2);
        //                ^ J11003 raw-type-generic-constructor
    }
}

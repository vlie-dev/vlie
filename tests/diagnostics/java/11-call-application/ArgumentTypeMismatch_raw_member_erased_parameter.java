//! tests: J11003 raw-member-erased-parameter
//! verdict: javac 27.0.1.1 reject h=42de97fd00e90f49 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@25:13 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@33:15 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@35:15 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@37:15 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@39:15 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@41:15
// The argument doesn't convert to the erasure of a raw type's member
// parameter (JLS 4.8): `<U extends T>` erases to `CharSequence` or `Number`,
// and `T[]` to `CharSequence[]` or `Number[]`.
class Box<T extends CharSequence> {
    void arr(T[] ts) {}

    <U extends T> void put(U u) {}

    <U extends Number> void num(U u) {}
}

class Outer<T extends Number> {
    class In {
        <U extends T> void put(U u) {}

        void arr(T[] ts) {}
    }
}

@SuppressWarnings({"rawtypes", "unchecked"})
class Sub extends Box {
    void g() {
        put(1);
        //  ^ J11003 raw-member-erased-parameter
    }
}

@SuppressWarnings({"rawtypes", "unchecked"})
class Use {
    void f(Box b, Outer.In i) {
        b.put(1);
        //    ^ J11003 raw-member-erased-parameter
        b.arr(new Integer[0]);
        //    ^ J11003 raw-member-erased-parameter
        b.num("x");
        //    ^ J11003 raw-member-erased-parameter
        i.put("x");
        //    ^ J11003 raw-member-erased-parameter
        i.arr(new String[0]);
        //    ^ J11003 raw-member-erased-parameter
    }
}

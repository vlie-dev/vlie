//! verdict: javac 27.0.1.1 reject h=0377fcfee4f6eef9 compiler.err.cant.resolve(-,kindname.class)@7:22 compiler.err.cant.apply.symbol.noargs(compiler.misc.wrong.number.type.args,kindname.method)@14:13 compiler.err.cant.apply.symbol.noargs(compiler.misc.wrong.number.type.args,kindname.method)@15:10 compiler.err.cant.apply.symbol.noargs(compiler.misc.explicit.param.do.not.conform.to.bounds,kindname.method)@16:10 compiler.err.cant.apply.symbol.noargs(compiler.misc.explicit.param.do.not.conform.to.bounds,kindname.method)@17:10
// A class whose superclass doesn't resolve still has its own methods, and
// javac's unresolved superclass has none to add, so a call whose explicit
// type arguments don't fit the method is reported beside the missing class:
// by their number (J11007) and by their bounds (J11011), whatever the
// argument count.
class Opaque extends Missing {
//                   ^ J06007
    <T> void m(T t) {}

    <T extends Number> void n(T t) {}

    void f(Opaque o) {
        this.<String, Integer>m("x"); //~ J11007 beside-an-unresolved-superclass
        o.<String, Integer>m("x"); //~ J11007 beside-an-unresolved-superclass
        o.<String>n("x"); //~ J11011 beside-an-unresolved-superclass
        o.<String>n("x", 1); //~ J11011 beside-an-unresolved-superclass
    }
}

//! tests: J06007 element-of-array-type-as-value
//! verdict: javac 27.0.1.1 reject h=40fb3e2ae5007cb6 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@5:20 compiler.err.unexpected.type@5:24 compiler.err.dot.class.expected@5:27 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@9:20 compiler.err.unexpected.type@9:21 compiler.err.dot.class.expected@9:24 compiler.err.unexpected.type@13:26 compiler.err.dot.class.expected@13:29
class AR {
    void m() {
        Object o = Nope[] + 1;
//~^ J06007 element-of-array-type-as-value
//~^^ J01089
//~^^^ J08006
        Object p = a[] + 1;
//~^ J06007 element-of-array-type-as-value
//~^^ J01089
//~^^^ J08006
        Object q = String[] + 3;
//~^ J01089
//~^^ J08006
    }
}

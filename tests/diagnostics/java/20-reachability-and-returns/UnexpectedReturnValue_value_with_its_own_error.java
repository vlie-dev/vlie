//! tests: J20005 value-with-its-own-error
//! verdict: javac 27.0.1.1 reject h=46251655f2d85cbd compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@8:16 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@8:18 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@14:16 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@14:17 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@20:20 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@20:21 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@30:16 compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@37:13
// javac reports the unexpected value at the position of the value's own
// tree, so an error at another position inside the value stays, and one at
// that same position doesn't.
class Main {
    void operator() {
        return x + 1;
//~^ J20005
//~^^ J06004
    }

    void parentheses() {
        return (x);
//~^ J20005
//~^^ J06004
    }

    void argument() {
        return call(x);
//~^ J20005
//~^^ J06004
    }

    int call(int value) {
        return value;
    }

    void name() {
        return x;
//~^ J20005
    }

    void valueOnTheNextLine() {
        return
//~^ J20005
            1;
    }
}

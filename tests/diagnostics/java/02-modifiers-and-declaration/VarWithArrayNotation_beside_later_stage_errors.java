//! tests: J02003 beside-later-stage-errors
//! verdict: javac 27.0.1.1 reject h=2c3984215443831d compiler.err.restricted.type.not.allowed.array@5:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@7:20 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@9:9
class C {
    void m() {
        var a[] = {1};
        //~^ J02003 beside-later-stage-errors
        String s = 1;
//~^ J08001
        undefinedName.foo();
//~^ J06004
    }
}

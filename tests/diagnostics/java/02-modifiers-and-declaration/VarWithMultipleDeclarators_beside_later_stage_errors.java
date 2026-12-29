//! tests: J02001 beside-later-stage-errors
//! verdict: javac 27.0.1.1 reject h=77e432d61d89969b compiler.err.restricted.type.not.allowed.compound@5:14 compiler.err.restricted.type.not.allowed.compound@8:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@10:17 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:20 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@14:9
class C {
    void m() {
        for (var i = 0, j = 1; i < j; i++) {
            //~^ J02001 beside-later-stage-errors
        }
        var a = 1, b = "s";
        //~^ J02001 beside-later-stage-errors
        int n = b;
//~^ J08001
        String t = a;
//~^ J08001
        undefinedName.foo();
//~^ J06004
    }
}

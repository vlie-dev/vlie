//! tests: J02003 hides-several-declarators
//! verdict: javac 27.0.1.1 reject h=0075d26227753ed6 compiler.err.restricted.type.not.allowed.array@5:9 compiler.err.restricted.type.not.allowed.array@7:9 compiler.err.cant.infer.local.var.type(compiler.misc.local.missing.init,-)@7:18
class C {
    void m() {
        var h[] = {1}, i = 2;
        //~^ J02003 hides-several-declarators
        var j[], k;
        //~^ J02003 hides-several-declarators
        //~^^ J02002
    }
}

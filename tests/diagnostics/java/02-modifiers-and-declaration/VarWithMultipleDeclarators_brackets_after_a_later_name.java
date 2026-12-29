//! verdict: javac 27.0.1.1 reject h=b0768bddbd02e3e8 compiler.err.restricted.type.not.allowed.compound@4:9 compiler.err.cant.infer.local.var.type(compiler.misc.local.array.missing.target,-)@4:20
class C {
    void m() {
        var h = 1, i[] = {2};
//~^ J02001 brackets-after-a-later-name
    }
}

//! verdict: javac 27.0.1.1 reject h=cace316edafbc837 compiler.err.illegal.start.of.expr@4:21 compiler.err.restricted.type.not.allowed.compound@4:23 compiler.err.cant.infer.local.var.type(compiler.misc.local.missing.init,-)@4:34
class C {
    void m() {
        int x = 1 + ; var a = 1, b;
//                  ^ J01008
//                    ^ J02001 after-syntax-error-on-its-line
//                               ^ J02002
    }
}

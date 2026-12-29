//! verdict: javac 27.0.1.1 reject h=b4c127a0425e5748 compiler.err.restricted.type.not.allowed.array@6:9 compiler.err.expected@6:23 compiler.err.cant.infer.local.var.type(compiler.misc.local.missing.init,-)@6:24
// javac reports brackets after a `var` name before it reads the next
// declarator, so the missing name after the comma hides nothing.
class C {
    void m() {
        var a[] = {1}, ;
//      ^ J02003 reported-before-later-syntax-error
//                    ^ J01006
    }
}

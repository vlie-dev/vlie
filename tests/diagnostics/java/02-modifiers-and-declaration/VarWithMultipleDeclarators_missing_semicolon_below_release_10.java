//! tests: J01001 var-type-name-below-release-10
//! release: 9
//! verdict: javac 27.0.1.1 reject h=5448f41f26f3ab3c compiler.warn.restricted.type.not.allowed@4:7 compiler.warn.restricted.type.not.allowed@8:12 compiler.warn.restricted.type.not.allowed@10:13 compiler.err.illegal.start.of.expr@10:28
class var {}
//~^ J27015

class C {
    void m(var x) {
        //~^ J27015
        var a = x, b = 1 + );
//                         ^ J01008
        //~^^ J27015
    }
}

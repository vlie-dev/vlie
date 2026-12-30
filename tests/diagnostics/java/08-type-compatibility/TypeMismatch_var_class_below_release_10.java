//! tests: J08001 local-of-type-var-below-release-10
//! release: 8
//! compilation: J33005 J33006 J33007
//! verdict: javac 27.0.1.1 reject h=9227126ab1385b88 compiler.warn.option.obsolete.source@0:0 compiler.warn.option.obsolete.suppression@0:0 compiler.warn.option.obsolete.target@0:0 compiler.warn.restricted.type.not.allowed@5:7 compiler.warn.restricted.type.not.allowed@10:13 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@10:21 compiler.warn.restricted.type.not.allowed@13:13 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@13:20
class var {}
//~^ J27015 type-declared-with-restricted-name

class Locals {
    void f() {
        var count = 1;
        //~^ J08001 local-of-type-var-below-release-10
        //~^^ J27015 restricted-name-as-a-type
        var name = "name";
        //~^ J08001 local-of-type-var-below-release-10
        //~^^ J27015 restricted-name-as-a-type
    }
}

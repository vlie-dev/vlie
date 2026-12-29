//! verdict: javac 27.0.1.1 reject h=76aeec1083552dfa compiler.err.prob.found.req(compiler.misc.unexpected.ret.val,-)@2:24
class T { T() { return 1; } }
             // ^^^^^^^^^ J20005 value-return-in-constructor

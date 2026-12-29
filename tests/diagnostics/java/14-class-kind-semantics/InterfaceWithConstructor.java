//! verdict: javac 27.0.1.1 reject h=ad05889a6045ca69 compiler.err.expected@2:20 compiler.err.intf.meth.cant.have.body@2:23 compiler.err.missing.ret.stmt@2:24
interface Foo { Foo() {} }
             // ^^^^^^^^ J14003 no-parameter-constructor

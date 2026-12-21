//! verdict: javac 25.0.5 reject h=50296340285a7043 compiler.err.expected@2:20 compiler.err.intf.meth.cant.have.body@2:38 compiler.err.missing.ret.stmt@2:39
interface Baz { Baz(String s, int n) {} }
             // ^^^^^^^^^^^^^^^^^^^^^^^ J14003 constructor-with-parameters

//! verdict: javac 27.0.1.1 reject h=478f4e489c88a34e compiler.err.expected@2:20 compiler.err.intf.meth.cant.have.body@2:28 compiler.err.missing.ret.stmt@2:29
interface Bar { Bar(int x) {} }
             // ^^^^^^^^^^^^^ J14003 constructor-with-parameters

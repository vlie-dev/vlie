//! verdict: javac 27.0.1.1 reject h=cdfd7aa4aac76892 compiler.err.intf.meth.cant.have.body@2:33
@interface Ann { String value() { return ""; } }
                             // ^^^^^^^^^^^^^^ J14004 element-with-body

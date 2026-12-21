//! verdict: javac 25.0.5 reject h=7b89197e730bd84f compiler.err.intf.meth.cant.have.body@2:37
@interface Tag { boolean required() { return true; } }
                                 // ^^^^^^^^^^^^^^^^ J14004 element-with-body

//! verdict: javac 25.0.5 reject h=e60c573677e4e5d0 compiler.err.intf.meth.cant.have.body@2:35
@interface Config { int timeout() { return 30; } }
                               // ^^^^^^^^^^^^^^ J14004 element-with-body

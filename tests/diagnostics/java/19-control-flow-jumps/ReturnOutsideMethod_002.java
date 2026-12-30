//! varies: the `return` sits in a static initializer
//! verdict: javac 27.0.1.1 reject h=0e580408f02a5318 compiler.err.initializer.must.be.able.to.complete.normally@3:13 compiler.err.ret.outside.meth@3:22
class Bar { static { return; } }
                  // ^^^^^^^ J19006 return-in-static-initializer
         // ^ J20002 return-in-initializer

//! verdict: javac 25.0.5 reject h=0e580408f02a5318 compiler.err.initializer.must.be.able.to.complete.normally@3:13 compiler.err.ret.outside.meth@3:22
//! varies: the `return` sits in a static initializer
class Bar { static { return; } }
                  // ^^^^^^^ J19006 return-in-static-initializer
         // ^ J20002 return-in-initializer

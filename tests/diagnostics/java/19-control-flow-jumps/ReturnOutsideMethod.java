//! verdict: javac 27.0.1.1 reject h=1b054cc77872177c compiler.err.initializer.must.be.able.to.complete.normally@2:13 compiler.err.ret.outside.meth@2:15
class Foo { { return; } }
           // ^^^^^^^ J19006 return-in-instance-initializer
         // ^ J20002 return-in-initializer

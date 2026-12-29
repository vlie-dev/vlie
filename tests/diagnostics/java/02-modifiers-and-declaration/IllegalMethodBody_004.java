//! varies: implicitly abstract interface method
//! verdict: javac 27.0.1.1 reject h=8b97e94c192207bb compiler.err.intf.meth.cant.have.body@3:24
interface I { void f() { } }
//                     ^^^ J02016 interface-abstract-method-with-body

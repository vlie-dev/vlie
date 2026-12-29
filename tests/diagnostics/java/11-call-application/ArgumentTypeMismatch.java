//! verdict: javac 27.0.1.1 reject h=f3056e686956e8ea compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@2:71
class A {} class B {} class T { static void g(A a) {} void f(B b) { g(b); } }
                                                                   // ^ J11003 unrelated-class-argument

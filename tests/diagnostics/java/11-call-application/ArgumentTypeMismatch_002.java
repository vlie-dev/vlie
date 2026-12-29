//! verdict: javac 27.0.1.1 reject h=6db52257920ffcd1 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@2:57
class T { static void h(int x) {} void f(boolean q) { h(q); } }
                                                     // ^ J11003 primitive-argument

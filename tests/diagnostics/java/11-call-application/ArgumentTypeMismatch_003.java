//! verdict: javac 25.0.5 reject h=6e14dfcbae5c50f4 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@3:72
//! varies: a primitive argument to a reference parameter
class Box {} class T { static void take(Box b) {} void f(int n) { take(n); } }
                                                                    // ^ J11003 primitive-argument

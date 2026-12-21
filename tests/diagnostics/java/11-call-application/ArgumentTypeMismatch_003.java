//! verdict: javac 25.0.5 reject h=6e14dfcbae5c50f4 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@2:72
class Box {} class T { static void take(Box b) {} void f(int n) { take(n); } }
                                                                    // ^ J11003 primitive-argument

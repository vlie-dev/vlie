//! verdict: javac 27.0.1.1 reject h=9d62b1d4652ed836 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@2:49
class T { String f(Integer i) { return (String) i; } }
                                    // ^^^^^^^^^^ J08007 jdk-classes

//! verdict: javac 27.0.1.1 reject h=64e8de477ba4195c compiler.err.expected@3:49 compiler.err.prob.found.req(compiler.misc.stat.expr.expected,-)@3:50 compiler.err.expected@3:53
import java.util.function.BiConsumer;
class Foo { BiConsumer<Integer, Integer> c = (a, 123) -> {}; }
//                                               ^^^ J01017 number-lambda-parameter
//                                               ^ J08019
//                                                  ^ J01001

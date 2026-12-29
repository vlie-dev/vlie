//! verdict: javac 27.0.1.1 reject h=92cbd72f8b3114de compiler.err.expected@3:49 compiler.err.illegal.start.of.expr@3:52
import java.util.function.BiConsumer;
class Foo { BiConsumer<Integer, Integer> c = (a, ++) -> {}; }
//                                               ^^ J01017 operator-lambda-parameter

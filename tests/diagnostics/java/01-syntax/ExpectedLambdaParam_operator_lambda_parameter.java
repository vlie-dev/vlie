//! verdict: javac 27.0.1.1 reject h=55922de75f0335bf compiler.err.expected@3:49 compiler.err.illegal.start.of.expr@3:52
import java.util.function.BiConsumer;
class Foo { BiConsumer<Integer, Integer> c = (a, ++) -> {}; }
//                                               ^^ J01017 operator-lambda-parameter
//                                                 ^ J01008

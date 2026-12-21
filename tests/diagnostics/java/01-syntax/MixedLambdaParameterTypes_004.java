//! verdict: javac 25.0.5 reject h=64a802c980101a7a compiler.err.invalid.lambda.parameter.declaration(compiler.misc.var.and.explicit.not.allowed,-)@2:82
import java.util.function.*; class Foo { BiFunction<Integer,Integer,Integer> f = (var x, int y) -> x + y; }
//                                                                               ^^^^^^^^^^^^^^ J01066 var-with-explicit

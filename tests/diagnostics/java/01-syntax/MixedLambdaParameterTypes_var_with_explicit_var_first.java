//! varies: var parameter before explicit type
//! verdict: javac 27.0.1.1 reject h=64a802c980101a7a compiler.err.invalid.lambda.parameter.declaration(compiler.misc.var.and.explicit.not.allowed,-)@3:82
import java.util.function.*; class Foo { BiFunction<Integer,Integer,Integer> f = (var x, int y) -> x + y; }
//                                                                               ^^^^^^^^^^^^^^ J01066 var-with-explicit

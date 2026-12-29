//! varies: implicit parameter before explicit type
//! verdict: javac 27.0.1.1 reject h=1fa0c7edd98f000f compiler.err.invalid.lambda.parameter.declaration(compiler.misc.implicit.and.explicit.not.allowed,-)@3:82 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@3:83 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@3:96
import java.util.function.*; class Foo { BiFunction<Integer,Integer,Integer> h = (x, int y) -> x + y; }
                                                                              // ^^^^^^^^^^ J01066 implicit-then-explicit
//~^^ J06007 untyped-lambda-parameter-read-as-a-type
//~^^^ J06004 untyped-lambda-parameter-use-in-the-body

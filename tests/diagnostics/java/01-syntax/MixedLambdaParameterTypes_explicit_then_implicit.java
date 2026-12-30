//! verdict: javac 27.0.1.1 reject h=cc59b4315d8dbd7a compiler.err.invalid.lambda.parameter.declaration(compiler.misc.implicit.and.explicit.not.allowed,-)@2:82 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:90 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:100
import java.util.function.*; class Foo { BiFunction<Integer,Integer,Integer> f = (int x, y) -> x + y; }
                                                                              // ^^^^^^^^^^ J01066 explicit-then-implicit
//~^^ J06007 untyped-lambda-parameter-read-as-a-type
//~^^^ J06004 untyped-lambda-parameter-use-in-the-body

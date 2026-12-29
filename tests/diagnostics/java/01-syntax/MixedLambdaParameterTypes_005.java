//! varies: var parameter with implicit parameter
//! verdict: javac 27.0.1.1 reject h=ae899bf1a7e527fc compiler.err.invalid.lambda.parameter.declaration(compiler.misc.var.and.implicit.not.allowed,-)@3:82 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@3:90 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@3:100
import java.util.function.*; class Foo { BiFunction<Integer,Integer,Integer> f = (var x, y) -> x + y; }
//                                                                               ^^^^^^^^^^ J01066 var-with-implicit
//~^^ J06007 untyped-lambda-parameter-read-as-a-type
//~^^^ J06004 untyped-lambda-parameter-use-in-the-body

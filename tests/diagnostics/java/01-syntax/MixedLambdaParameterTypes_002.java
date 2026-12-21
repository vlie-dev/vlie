//! verdict: javac 25.0.5 reject h=02cd38882fdb19b0 compiler.err.invalid.lambda.parameter.declaration(compiler.misc.implicit.and.explicit.not.allowed,-)@2:80 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:91 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:101
import java.util.function.*; class Foo { BiFunction<String,Integer,String> g = (String s, n) -> s + n; }
                                                                            // ^^^^^^^^^^^^^ J01066 explicit-then-implicit
//~^^ J06007 untyped-lambda-parameter-read-as-a-type
//~^^^ J06004 untyped-lambda-parameter-use-in-the-body

//! verdict: javac 27.0.1.1 reject h=3f4837ffca770e74 compiler.err.invalid.lambda.parameter.declaration(compiler.misc.var.and.explicit.not.allowed,-)@2:82 compiler.err.cant.infer.local.var.type(compiler.misc.local.self.ref,-)@2:94
import java.util.function.*; class Foo { BiFunction<Integer,Integer,Integer> f = (int x, var y) -> x + y; }
//~^ J02002 var-lambda-parameter-after-a-typed-one
//~^^ J01066 var-with-explicit

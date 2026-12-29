//! verdict: javac 27.0.1.1 reject h=062b5412e4b1c29f compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@12:37 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@14:37
import java.util.function.Function;
import java.util.function.Predicate;

// An explicitly typed lambda for a wildcard-parameterized target takes the
// parameterization its parameter types infer (JLS 18.5.3): `(Integer i)`
// infers `Predicate<Integer>`, which is a `Predicate<? extends Number>` but
// no `Predicate<? super Number>`, and `Function<Integer, ?>` is no
// `Function<? super String, ?>`.
class Wild {
    Predicate<? extends Number> ok = (Integer i) -> true;
    Predicate<? super Number> bad = (Integer i) -> true; //~ J08001 explicit-lambda-parameterization-outside-wildcard-target
    Function<?, ?> f = (String s) -> 1;
    Function<? super String, ?> g = (Integer i) -> 1; //~ J08001 explicit-lambda-parameterization-outside-wildcard-target
}

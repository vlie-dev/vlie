//! verdict: javac 27.0.1.1 reject h=2355e378d03d5b47 compiler.err.prob.found.req(compiler.misc.incompatible.arg.types.in.lambda,-)@11:15
// `F2<?>` for `(String x, Integer y)`: both parameters are `F2`'s `A`, which
// JLS 18.5.3 can't make both `String` and `Integer`; javac parameterizes `F2`
// by the first and reports the second parameter, `incompatible.arg.types.in.
// lambda`. `(String x, String y)` agrees on `A`.
interface F2<A> {
    void m(A x, A y);
}

class Conflict {
    F2<?> f = (String x, Integer y) -> {}; //~ J08026 explicit-parameters-conflict-on-one-type-argument
    F2<?> g = (String x, String y) -> {};
}

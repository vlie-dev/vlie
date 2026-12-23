//! expect: none
//! verdict: javac 25.0.5 accept h=e4e0e99876b8692c
// A lambda parameter inferred as a multi-bounded type parameter reaches every bound.
import java.util.function.Function;

interface A { void a(); }
interface B { int b(); }

class LambdaParamOfMultiBoundTypeParam_negative {
    static <T> int apply(T t, Function<T, Integer> fn) { return fn.apply(t); }

    <T extends A & B> int g(T t) {
        t.a();
        return apply(t, x -> x.b());
    }

    <T extends A & B> int h(T t) {
        return apply(t, x -> { x.a(); return x.b(); });
    }
}

//! tests: J15017 deprecated-on-local-or-parameter
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=544f32aec66d44fd compiler.warn.deprecated.annotation.has.no.effect(-,kindname.variable)@9:29 compiler.warn.deprecated.annotation.has.no.effect(-,kindname.variable)@11:45 compiler.warn.deprecated.annotation.has.no.effect(-,kindname.variable)@16:25 compiler.warn.deprecated.annotation.has.no.effect(-,kindname.variable)@18:31
import java.util.function.BiFunction;
import java.util.function.Function;

class Holder {
    BiFunction<Integer, Integer, Integer> typed = (
        @Deprecated Integer a,
        //                  ^ J15017 deprecated-on-local-or-parameter
        final @java.lang.Deprecated Integer b
        //                                  ^ J15017 deprecated-on-local-or-parameter
    ) -> a + b;

    BiFunction<Integer, Integer, Integer> inferred = (
        @Deprecated var a,
        //              ^ J15017 deprecated-on-local-or-parameter
        final @Deprecated var b
        //                    ^ J15017 deprecated-on-local-or-parameter
    ) -> a + b;

    // Near misses: untyped lambda parameters carry no @Deprecated.
    BiFunction<Integer, Integer, Integer> untyped = (a, b) -> a + b;
    Function<Integer, Integer> single = a -> a;
}

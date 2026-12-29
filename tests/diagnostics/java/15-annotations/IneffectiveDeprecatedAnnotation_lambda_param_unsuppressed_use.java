//! tests: J15017 deprecated-on-local-or-parameter
//! tests: J30002 inside-deprecated-local-or-parameter
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=993a7f820ff2a944 compiler.warn.deprecated.annotation.has.no.effect(-,kindname.variable)@14:61 compiler.warn.has.been.deprecated@14:70 compiler.warn.deprecated.annotation.has.no.effect(-,kindname.variable)@18:60 compiler.warn.has.been.deprecated@18:69
// ===== file: Old.java =====
class Old {
    @Deprecated
    static int use(int x) { return x; }
}
// ===== file: Holder.java =====
import java.util.function.Function;

class Holder {
    Function<Integer, Integer> typed = (@Deprecated Integer a) -> Old.use(a);
    //                                                      ^ J15017 deprecated-on-local-or-parameter
    //~^^ J30002 inside-deprecated-local-or-parameter

    Function<Integer, Integer> inferred = (@Deprecated var b) -> Old.use(b);
    //                                                     ^ J15017 deprecated-on-local-or-parameter
    //~^^ J30002 inside-deprecated-local-or-parameter
}

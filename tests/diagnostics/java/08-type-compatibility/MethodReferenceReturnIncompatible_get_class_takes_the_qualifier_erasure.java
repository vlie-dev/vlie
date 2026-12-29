//! tests: J08027 get-class-takes-the-qualifier-erasure
//! verdict: javac 27.0.1.1 reject h=625c2c37ce703fe3 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.mref,-)@11:71 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.mref,-)@13:51
// A reference to `getClass` returns `Class<? extends` the erasure of its
// qualifier's type `>` (JLS 4.3.2, 15.13.2), so a `RuntimeException`'s is no
// `Class<? extends String>`, unbound or bound.
import java.util.function.Function;
import java.util.function.Supplier;

class Probe {
    void use(RuntimeException failure) {
        Function<RuntimeException, Class<? extends String>> unbound = RuntimeException::getClass;
//                                                                    ^ J08027 get-class-takes-the-qualifier-erasure
        Supplier<Class<? extends String>> bound = failure::getClass;
//                                                ^ J08027 get-class-takes-the-qualifier-erasure
    }
}

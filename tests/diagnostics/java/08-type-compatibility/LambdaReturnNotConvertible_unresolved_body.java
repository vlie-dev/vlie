//! tests: J08009 unresolved-body
//! tests: J08019 unresolved-target
//! tests: J08020 unresolved-target
//! tests: J08021 unresolved-target
//! tests: J08022 unresolved-target
//! tests: J08023 unresolved-target
//! tests: J08024 unresolved-target
//! tests: J08025 unresolved-component
//! tests: J08026 unresolved-target
//! tests: J08027 unresolved-qualifier
//! tests: J08028 unresolved-target
//! tests: J08034 unresolved-qualifier
//! tests: J08042 unresolved-body
//! tests: J08043 unresolved-target
//! tests: J08044 unresolved-target
//! tests: J08045 unresolved-qualifier
//! tests: J08046 unresolved-qualifier
//! tests: J08047 unresolved-qualifier
//! tests: J08048 unresolved-target
//! verdict: javac 27.0.1.1 reject h=9c1b974cc642a6b7 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@27:12 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@31:9 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@33:9 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@35:9 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@37:9 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@39:9 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@41:9 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@43:25 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@45:32 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@47:40 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@50:14
import java.util.function.Function;
import java.util.function.IntSupplier;
import java.util.function.Supplier;

class FunctionalExpressionUnresolved {
    void take(Runnable r) {}
    void f(Missing m) {
//         ^ J06007
        Supplier<Integer> s1 = () -> m;
        IntSupplier s2 = () -> m;
        Missing t1 = () -> 1 + 1;
//      ^ J06007
        Missing t2 = () -> {};
//      ^ J06007
        Missing t3 = () -> { return 1; };
//      ^ J06007
        Missing t4 = () -> true ? 1 : 2;
//      ^ J06007
        Missing t5 = (String x) -> {};
//      ^ J06007
        Missing<?> t6 = (String x) -> {};
//      ^ J06007
        Object inter = (Missing & Runnable) () -> {};
//                      ^ J06007
        Supplier<Integer> r1 = Missing::get;
//                             ^ J06004
        Function<Integer, String> r2 = Missing::toString;
//                                     ^ J06004
        Runnable r3 = m::run;
        take(Missing::op);
//           ^ J06004
    }
}

//! tests: J08002 unresolved-operand
//! tests: J08003 unresolved-receiver
//! tests: J08004 unresolved-receiver
//! tests: J08005 unresolved-operand
//! tests: J08006 unresolved-name
//! tests: J08007 unresolved-operand
//! tests: J08008 unresolved-operand
//! tests: J08011 unresolved-lock
//! tests: J08012 unresolved-operand
//! tests: J08013 unresolved-target
//! tests: J08014 unresolved-iterable
//! tests: J08015 unresolved-resource
//! tests: J08016 unresolved-pattern-type
//! tests: J08018 unresolved-pattern-type
//! tests: J08031 unresolved-type
//! tests: J08040 unresolved-constant
//! tests: J08041 unresolved-constant
//! xlint: lossy-conversions
//! verdict: javac 27.0.1.1 reject h=7e890b064d70a144 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@23:10 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@25:12 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@27:25 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@32:22 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@38:9 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@42:35 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@44:35 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@46:20
import java.util.List;

class TypeCompatibilityUnresolved {
    List<Missing<Integer>> field;
//       ^ J06007
    void f(Missing m, byte b, Object o) {
//         ^ J06007
        byte narrowed = Missing.VALUE;
//                      ^ J06001
        m.foo();
        var elem = m[0];
        boolean eq = m == "a";
        Object val = Missing;
//                   ^ J06004
        String cast = (String) m;
        int sum = m + 1;
        synchronized (m) {}
        b += m;
        Missing arr = { 1 };
//      ^ J06007
        for (Object item : m) {}
        try (m) {}
        boolean p1 = o instanceof Missing(var x);
//                                ^ J06007
        boolean p2 = o instanceof Missing(var x, var y);
//                                ^ J06007
        String s = Missing.STR + "ࠀ";
//                 ^ J06001
    }
}

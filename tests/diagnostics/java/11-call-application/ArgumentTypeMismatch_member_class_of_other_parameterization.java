//! tests: J11003 member-class-of-other-parameterization
//! verdict: javac 27.0.1.1 reject h=fad7368d3d2eed60 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@14:14
// An inner class under one parameterization of its enclosing class is no
// inner class under another (JLS 4.10.2): a `List<Outer<Integer>.Inner>`
// doesn't pass where a `List<Outer<String>.Inner>` is declared.
import java.util.List;

class Outer<T> {
    class Inner { }

    static void take(List<Outer<String>.Inner> inners) { }

    static void m(List<Outer<Integer>.Inner> integers, List<Outer<String>.Inner> strings) {
        take(integers);
//           ^ J11003 member-class-of-other-parameterization
        take(strings);
    }
}
